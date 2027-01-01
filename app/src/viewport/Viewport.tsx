/**
 * Viewport — M2 interactive 3D viewport.
 *
 * Wires together:
 *   - THREE.js WebGL2 renderer + PerspectiveCamera
 *   - OrbitControls with SketchUp-style bindings:
 *       middle-drag  → orbit
 *       wheel        → dolly toward cursor
 *     (right-drag is Fly — docs/design/fly-navigation.md — not a pan, unless
 *      the right-drag pan setting is on; pan is also Shift+middle-drag or
 *      the Pan tool)
 *   - CueLayer (snap-point overlay, rebuilt each pointer move)
 *   - SnapService (wraps Scene.snap with ground-plane fallback)
 *   - SceneRenderer (live object + sketch geometry, refreshed after commits)
 *   - ToolController routing pointer events to the active Tool
 *   - RectangleTool + PushPullTool + SelectTool + Move/Rotate/Scale
 *   - runUndo/runRedo (the keymap's Undo/Redo commands land here via App)
 *   - Ground grid
 *   - : context path navigation, group-aware picking
 */

import { operandTriangles as countOperandTriangles } from './operandTriangles'
import { plural, t } from '@lingui/core/macro'
import { isComposingKey } from '../input/keyboard'
import { chordFromEvent, chordToString } from '../keymap/chord'
import { commandForChord } from '../keymap/keymap'
import { isTextFieldFocused } from '../clipboard/textFieldPaste'
import { shownAnnotationIds } from './shownAnnotations'
import { guideSpanOf } from './guideWindow'
import { useEffect, useLayoutEffect, useRef } from 'react'
import * as THREE from 'three'
import { OrbitControls } from 'three/examples/jsm/controls/OrbitControls.js'
import { wheelDeltas } from './wheelDelta'
import { followCameraUp, isInverted, levelledUp, levelOrbitAxis } from './orbitAxis'
import { createScrollGesture, scrollAction } from './scrollNavigation'
import { insetFramingTarget } from './framingTarget'
import { Line2 } from 'three/examples/jsm/lines/Line2.js'
import { LineMaterial } from 'three/examples/jsm/lines/LineMaterial.js'
import { LineGeometry } from 'three/examples/jsm/lines/LineGeometry.js'
import { updateFatLineResolutions } from './fatLine'
import { CANVAS_CLEAR_COLOR, MODEL_LIGHT_RIG, MODEL_SUN_POSITION, REFLECTION_STRENGTH } from './sceneLook'
import { createReflectionEnvironment } from './studioEnvironment'
import { type PartFrame, buildPartAxes, editedInstance, disposePartAxes, framesForSelection, setPartAxesResolution, updatePartAxesScale } from './partAxes'
import { currentRealisticMaterials, getShowPartAxes } from '../settings/view'
import { RenderScheduler } from './renderScheduler'
import {
  renderPrintPages as runPrintPass,
  afterPrintPasses,
  computeViewPlaneExtent,
  type PrintPageRequest,
  type PrintRenderOptions,
  type ViewPlaneExtent,
} from './printPass'
import { prefersReducedMotion, isMac } from '../platform'
import { DEPTH_BIAS } from './depthPolicy'
import type { Scene as WasmScene, DocChangeJs } from '../wasm/loader'
import type { HealthOverlay } from '../health/healthReport'
import { CueLayer, REFERENCE_EDGE_COLOR } from './CueLayer'
import { SiblingPreviewMirror } from './siblingPreview'
import { DrawPlaneCueLayer, planeCueFor, type PlaneCueSpec } from './DrawPlaneCueLayer'
import { FaceCueLayer, type FaceCueShown, type FaceCueSource } from './FaceCueLayer'
import { mapThroughPose } from './faceCueGeometry'
import { pipArrowKey, type DrawPlaneState, type PlanePip } from '../tools/drawPlane'
import { cantReadEntry, isFovEntryKey, keptEntry, noteTypedAttempt, openEntryClass, reportTypedEntry, typedEntryBlocked, shownEntry } from '../tools/typedEntry'
import { carriedGuides, soleGuideTarget } from '../tools/guideTarget'
import { viewTurnEye, viewTurnRotation, viewTurnUp } from './viewTurn'
import { PLANE_PIPS, cursorPlaneOf, pipClickAction, pipEnabledFor, pipWillReleaseFor, type PipContext } from './drawPlanePips'
import { SnapService, SNAP_RADIUS_PX } from './snapService'
import { SceneRenderer, type AnnotationDrawing, type RefreshTouched, type RenderMode } from './SceneRenderer'
import { appSceneEnv } from './appSceneEnv'
import { buildAncestorChain, closedGroupFace, computeLitInstances, resolvePickToSelectable } from './pickResolve'
export { buildAncestorChain, computeLitInstances, resolvePickToSelectable } from './pickResolve'
import { expandByVisibleObject } from './visibleBounds'
import { SectionManager } from './sectionManager'
import { isVisiblePartSnap, isClearFaceSnap, classifyTapeHold } from './tapePartsGate'
import * as inputRecorder from '../recording/inputRecorder'
import { isViewerEvent } from '../viewer/viewerRoot'
import { settingsPageOpen } from '../settingsEscape'
import { isHeldModifierKey } from './heldModifierKey'
import { getBusy, pulseBusy, subscribeBusy } from '../api/busyState'
import { busyBlocks, busyClass } from '../busy/commandClass'
import { TOOL_ACTIONS } from '../tools/toolActions'
import { isTypedEntryKey } from '../tools/retypeWindow'
import { typedValueUnusedMessage } from './typedValueUnused'
import { ToolController } from '../tools/ToolController'
import type { ToolContext, ToolRegistration } from '../tools/toolRegistration'
import { toolRegistration } from '../tools/registrations'
import { usableTool } from '../tools/toolRegistry'
import { draftEdgesToErase, inHistoryBracket } from '../tools/transformSelection'
import { placeCopyBeside } from '../clipboard/linkedPaste'
import { explodeInstances, ungroupGroups } from '../explodeActions'
import { isLinkedSet } from '../linkedCopies'
import { routeBooleanMany, subtractThroughPlacement, opLabel, OP_SUBTRACT } from './placementBoolean'
import { unlinkedLabel, unlinkedToJoin, cutOnlyThisOne, cutOneSolidAtATime } from '../linkedCopyCopy'
import { DEFAULT_POLYGON_SIDES } from '../tools/PolygonTool'
import type { TouchedIds } from '../tools/offsetShared'
import { PaintTool, MATERIAL_SENTINEL, type PaintFillPlan } from '../tools/PaintTool'
import type { LinkedPaint } from '../linkedNoticeReach'
import { PositionTextureTool } from '../tools/PositionTextureTool'
import { MoveTool } from '../tools/MoveTool'
import { RotateTool } from '../tools/RotateTool'
import { ScaleTool } from '../tools/ScaleTool'
import { copyAllowed, lockHintFor } from '../lock/lockModel'
import { FlipTool, flipAlongAxis } from '../tools/FlipTool'
import { TapeMeasureTool, type RescaleConfirmInfo, type SessionScopeIds } from '../tools/TapeMeasureTool'
export type { RescaleConfirmInfo } from '../tools/TapeMeasureTool'
import { ProtractorTool } from '../tools/ProtractorTool'
import { SliceTool } from '../tools/SliceTool'
import { SectionPlaneTool } from '../tools/SectionPlaneTool'
import { EditVertexTool } from '../tools/EditVertexTool'
import { TextPlaceTool, type TextPlacement } from '../tools/TextPlaceTool'
import { LibraryPlaceTool, type LibraryPlacement } from '../tools/LibraryPlaceTool'
import { pastedDrawingRefs } from '../clipboard/drawingClipboard'
import { PlaceImageTool, type ImagePlacement } from '../tools/PlaceImageTool'
import { readImageInfo } from '../tools/imageInfo'
import { CAMERA_HANDOFF_TOOL_NAMES } from '../panels/cameraHandoffTools'
import { PositionCameraTool } from '../tools/PositionCameraTool'
import { LookAroundTool, LOOK_AROUND_RAD_PER_PIXEL } from '../tools/LookAroundTool'
import { WalkTool } from '../tools/WalkTool'
import {
  DEFAULT_EYE_HEIGHT_M,
  forwardFromYawPitch,
  headingFromForward,
  lookAroundDrag,
  type V3 as WalkV3,
} from '../tools/cameraWalkMath'
import { FLY_SCROLL_LOOK_GAIN, FlyIntegrator, flyKeyForCode, formatFlySpeed } from './flyNavigation'
import { createDeviceNavigator, type DeviceNavigator } from './deviceNavigator'
import { createNavigationMarks } from './navigationMarks'
import { onDeviceMotion, type V3 as DeviceV3 } from '../input/navigationDevice'
import { dialogOwnsKeyboard } from '../keymap/useKeymap'
import { getSpaceMouseSettings, shapeMotion, subscribeSpaceMouseSettings } from '../settings/spaceMouse'
import { FlyCursorLock, chooseFlyCursorLockProvider, flyLookDelta } from './flyCursorLock'
import { isTauri } from '../io/fileHost'
import { AxesTool } from '../tools/AxesTool'
import { getDrawingAxes, type DrawingAxes } from '../tools/drawingAxes'
import { DimensionTool } from '../tools/DimensionTool'
import { TextTool, type PlacedLeader } from '../tools/TextTool'
import { parseKernelErrorCode, kernelErrorMessage, friendlyErrorText } from '../kernelErrors'
import type { Ray, ApertureBasis } from './math'
import {
  axisDashGapWorld,
  axisDashGapWorldFromWorldPerPixel,
  orthoZoomBounds,
  tanHalfFovRad,
  scaleCameraAboutOrigin,
  scaleViewLimits,
  zoomExtentsViewLimits,
  viewLimitsWideningRatio,
  intersectGroundPlane,
  MOUNT_LIMITS,
  HOME_EYE_OFFSET,
  type CameraViewLimits,
} from './math'
import { dynamicClipPlanes, groundHitIsUsable, targetAtDepth, zoomFloorFor } from './cameraDepth'
import { CameraRig, DEFAULT_FOV_DEG, type Projection, isBehindCamera, turnedEyePosition } from './cameraRig'
import { guideLinePickSamples, segmentPickSamples, type PickSample } from './screenPick'
import { drawnPointVisible, meshWritesDepth, type DrawnVisibilityDeps } from './drawnVisibility'
import { worldFaceNormal } from '../tools/faceDraw'
import { fovReadoutText, activeCameraToolForName } from './fovReadout'
import { parseFovEntry } from './fovUnits'
import {
  beginFovDrag,
  decideFovDragMode,
  fovAfterWheel,
  fovDragValue,
  type FovDragState,
} from './fovDrag'
import { shouldSkipToolSwitch } from './toolSwitchGuard'
import { NO_REST, isEmptyRest, resolveHideRest, sameRest, type HiddenIds } from './hideRest'
import { effectiveHidden, isPickHidden, isolationBaseline, resolveIsolation, sameTargets, sameView, type IsolationBaseline, type IsolationScene, type IsolationTarget, type IsolationView } from './isolation'
import { worldBoundsForSelection } from '../panels/objectBounds'
import type { Snap, SnapConstraint, StrokeSample, StrokeSolid, Tool, EditContext, OnMeasurement } from '../tools/types'
import { REFERENCE_EDGE_SNAP_PX, ReferenceEdgeTracker, gestureCanUse, parallelSnap, type ReferenceEdge } from '../tools/referenceEdge'
import { toolHasArmedGesture } from '../tools/types'
import { rayPlaneIntersect, subV3, addV3, perpComponentV3, type V3 } from './geoHelpers'
import { readAnnotation, commitAnnotationText, initialEditorText, type AnnotationSnapshot } from './annotationEdit'
import { collectLeafIds, isDraftKind, nodeEq, nodeKey, nodeRefFromJs, placementLabel, resolveLabel, selKey, structuralSelection, treeIndexOf, type NodeRef, type SelItem, type SelectMode } from '../panels/treeModel'
import { selectModeFor, isModifiedSelectPress } from './selectModifiers'
import { translateTypedKey, typedKeyEvent, type LockedTool } from './shiftEntryKey'
import { effectiveDecimalMark, subscribeEffectiveDecimalMark } from '../settings/decimalMark'
import { deleteStepLabel } from './deleteLabel'
import { baseBindingFor, desiredDragState, switchDragTo, orbitDragState, setPreciseOrbit, forceBaseAfterPress, stopInertia, type SwitchableDrag } from './orbitDragSwitch'
import { MarqueeProjector, WINDOW_COVERAGE_MIN, boundsCoverage, emptyScreenBounds, normalizedRect, type MarqueeMode, type MarqueeRect, type ScreenBounds } from './marquee'
import { applyAffineToPoint, composeAffine, type Affine } from '../tools/transformMath'
import { dragMoveGuides, dragMoveTargets, exceedsDragThreshold } from './dragMove'
import { DragCommitGate, gestureInFlight } from './dragCommit'
import {
  loupePress,
  loupeMove,
  loupeTick,
  loupeRelease,
  loupeCancel,
  LOUPE_IDLE,
  LOUPE_HOLD_MS,
  type LoupeState,
} from './loupeGesture'
import { inferenceKindLabel } from './InferenceTooltip'
import {
  beginZoomWindowDrag as beginZoomWindowDragState,
  updateZoomWindowDrag as updateZoomWindowDragState,
  finishZoomWindowDrag as finishZoomWindowDragRect,
  zoomWindowDistance,
  type ZoomWindowDragState,
} from './zoomWindowDrag'
import { CleanModifierTap } from './cleanModifierTap'
import { MultiClickTracker } from './multiClick'
import { highlightSetsFor, type HighlightDeps } from './highlightSets'
import { instanceSketchUnderRay, resolveSelectableRef, selectionScopeActive, type InstanceSketchPick, type ResolveDeps, type SelectScene } from '../tools/snapSelection'
import { SMOOTH_BOOLEAN_NOTE, operandsHaveSmooth } from '../panels/smoothActions'
import {
  draftRef,
  geometryOf,
  isDraftRef,
  objectsOf,
  readPlaneUnits,
  resolveDraft,
  keysToArray,
  ctxOfSketchUnits,
  widenCurveRef,
} from '../tools/planeUnits'
import { runDraft, setDraftSolidSelector } from '../tools/draftCommit'
import { dedupeRefs, invertWithin, objectDrawingIslands } from './drawnSelection'
import { contextSelectableRefs, marqueeDrawnRefs } from './contextSelection'
import { cursorFor as toolIconCursor } from '../tools/toolIcons'
import { copyBadgeText } from '../tools/copyMode'
import { getCopiesLinked, subscribeCopiesLinked } from '../settings/editing'
import {
  getShowToolPointer,
  subscribeShowToolPointer,
  getAnimateViewChanges,
  getSmoothCamera,
  getTrackpadNavigation,
  subscribeSmoothCamera,
  getRightButtonPan,
  subscribeRightButtonPan,
  getZoomWheelSpeed,
  subscribeZoomWheelStop,
  shouldAnimateCamera,
  inertiaEnabled,
  resolveToolCursor,
  mayReapplyToolCursor,
} from '../settings/view'

/** The canvas cursor for a tool — the tool-shaped icon, or the plain arrow
 *  when Settings ▸ View ▸ Show tool pointer is off. */
export function cursorFor(...args: Parameters<typeof toolIconCursor>): string {
  return resolveToolCursor(getShowToolPointer(), () => toolIconCursor(...args))
}
import { getResolvedTheme, subscribe as subscribeTheme, type ResolvedTheme } from '../settings/theme'
import { buildShopGradientTextureFromToken } from './shopGradientBackground'
import { readAppliedTheme } from '../theme/applyTheme'
import { setPickAperture, setPickRenderMode } from '../tools/pickPolicy'
import { pushActiveScope } from './pickScope'
import { followsViewPlane, hoversFace, leftCanvasBounds, replaysWithoutSnap, shouldReplayHeldPointer } from './heldPointerReplay'
import { getLengthSystem, getLengthUnit, homeFramingScale, subscribe as subscribeLengthUnit } from '../settings/units'
import type { EnterOutcome } from '../api/liveBridge'
import { parseSectionJson } from '../scenes/scenesModel'
import { InfiniteGrid } from './InfiniteGrid'
import { documentBackdropColors } from './documentBackdrop'

/** The backdrop part of a document's view style (`view_style_json`). */
export interface ViewStyleColors {
  background: [number, number, number]
  sky: [number, number, number] | null
  ground: [number, number, number] | null
  /** The section cut outline's color and width in pixels (`null`/absent: Hew's own). */
  sectionCutColor?: [number, number, number] | null
  sectionCutWidth?: number | null
}
import { SketchHoverGate } from './sketchHoverGate'
import { isRenderStatsActive, recordRender } from './renderStats'
import {
  currentGpuEnvironment,
  webglUnavailableMessage,
  sessionRenderProfile,
  shouldShowSoftwareNotice,
} from './gpuCapability'

/** The placements to remove when `nodes` delete every member of `component`
 *  and none of its drawing stays; `false` when its members delete one by one. */
function placementsOfEmptied(scene: WasmScene, component: bigint, nodes: readonly NodeRef[]): bigint[] | false {
  const members = Array.from(scene.component_member_objects(component))
  const going = new Set(nodes.filter((n) => n.kind === 'object').map((n) => n.id))
  if (members.length === 0 || !members.every((id) => going.has(id))) return false
  const drawingStays = Array.from(scene.component_member_sketches(component)).some(
    (s) => !nodes.some((n) => n.kind === 'sketch' && n.id === s) && scene.sketch_lines(s).length > 0,
  )
  if (drawingStays) return false
  // A placement inside another component cannot be removed from here.
  const placements = Array.from(scene.instances_of(component))
  return placements.every((id) => scene.node_is_live(2, id)) && placements
}

/**
 * Centered message overlay shown over the viewport when the WebGL2 context is
 * unavailable or has been lost. WebKitGTK (the Linux/Tauri webview) drops the GL
 * context more readily than Chromium does — on suspend/resume or a GPU/driver
 * reset — and a dropped context otherwise leaves a frozen grey canvas with no
 * explanation. The node is absolutely positioned, so its container must be
 * `position: relative`.
 */
function buildViewportOverlay(title: string, detail: string | readonly string[]): HTMLDivElement {
  const overlay = document.createElement('div')
  overlay.className = 'viewport-overlay'
  overlay.style.cssText = [
    'position:absolute', 'inset:0', 'display:flex', 'flex-direction:column',
    'align-items:center', 'justify-content:center', 'gap:8px', 'padding:24px',
    /* oxlint-disable lingui/no-unlocalized-strings -- CSS text, not copy */
    'text-align:center', 'background:var(--surface-panel, #d0d0d0)', 'color:var(--text-primary, #333)',
    'font-family:system-ui,sans-serif', 'z-index:10', 'pointer-events:none',
    /* oxlint-enable lingui/no-unlocalized-strings */
  ].join(';')
  const h = document.createElement('div')
  h.textContent = title
  // oxlint-disable-next-line lingui/no-unlocalized-strings -- CSS text, not copy
  h.style.cssText = 'font-size:16px;font-weight:600'
  overlay.appendChild(h)
  const lines = typeof detail === 'string' ? [detail] : detail
  for (const line of lines) {
    const p = document.createElement('div')
    p.textContent = line
    // oxlint-disable-next-line lingui/no-unlocalized-strings -- CSS text, not copy
    p.style.cssText = 'font-size:13px;max-width:36em;line-height:1.4;opacity:0.8'
    overlay.appendChild(p)
  }
  return overlay
}

/**
 * One-time, non-blocking notice pinned to the top of the viewport when the
 * session is running on a software rasterizer (see gpuCapability.ts). Unlike
 * `buildViewportOverlay` this never blocks the view — modeling continues under
 * it — and it carries a Dismiss button, so the container ignores pointer
 * events while the button alone accepts them (a stray click near the top of
 * the viewport must still reach the canvas).
 */
function buildSoftwareNotice(onDismiss: () => void): HTMLDivElement {
  const notice = document.createElement('div')
  notice.className = 'viewport-software-notice'
  notice.style.cssText = [
    // Below the camera-preset button row (top-left, ~40px tall) so the
    // notice never visually covers controls.
    /* oxlint-disable lingui/no-unlocalized-strings -- CSS text, not copy */
    'position:absolute', 'top:52px', 'left:50%', 'transform:translateX(-50%)',
    'display:flex', 'align-items:center', 'gap:12px', 'padding:8px 14px',
    'max-width:calc(100% - 48px)',
    'background:var(--surface-panel, #d0d0d0)', 'color:var(--text-primary, #333)',
    'border:1px solid var(--border-strong, rgba(0,0,0,0.2))', 'border-radius:6px',
    'box-shadow:var(--shadow-chip, 0 2px 8px rgba(0,0,0,0.25))',
    'font-family:system-ui,sans-serif', 'font-size:12.5px', 'line-height:1.4',
    /* oxlint-enable lingui/no-unlocalized-strings */
    'z-index:9', 'pointer-events:none',
  ].join(';')
  const text = document.createElement('span')
  text.textContent = t`Running without graphics acceleration — large models will be slow.`
  notice.appendChild(text)
  const button = document.createElement('button')
  button.type = 'button'
  button.textContent = t`Dismiss`
  button.setAttribute('aria-label', t`Dismiss the graphics-acceleration notice`)
  button.style.cssText = [
    'pointer-events:auto', 'cursor:pointer', 'font:inherit', 'font-weight:600',
    'background:none', 'border:none', 'padding:0', 'color:inherit',
    'text-decoration:underline', 'white-space:nowrap',
  ].join(';')
  button.addEventListener('click', onDismiss)
  notice.appendChild(button)
  return notice
}

/**
 * Live inference-cursor info for the inference tooltip chip
 * (`07_inference_feedback.md`) — a DOM overlay App.tsx positions at
 * (screenX, screenY), so unlike `onStatusChange`'s plain status-bar text
 * this needs screen-space coordinates. `direction` is passed through
 * unprocessed (not pre-resolved to an axis/color) so the tooltip component
 * can call `axisColorForDirection` itself, keeping this callback a thin,
 * additive forward of data already available at the existing pointer-move
 * call site — no new geometry logic added to Viewport.tsx.
 *
 * `frame` is the drawing-axes frame `direction` should be tested against
 * (tool-parity §4 — movable drawing axes): `publishSnapCues` reads it fresh
 * via `getDrawingAxes(wasmScene)` alongside `direction`, so the tooltip/dot
 * color a moved frame's own axis correctly instead of dropping to neutral.
 * Undefined only if a caller builds `InferenceInfo` without it (treated as
 * world identity downstream, in `inferenceColor.ts`).
 */
export interface InferenceInfo {
  kind: string
  screenX: number
  screenY: number
  direction?: [number, number, number]
  frame?: DrawingAxes
  /** The snap is a REFERENCE, not the committed point: the active tool
   *  projected it onto its drawing plane (see `Tool.snapProjected`). The chip
   *  qualifies the label so it stops claiming a snap that was not honoured. */
  projected?: boolean
  /** The hit leaf under the cursor and, for instanced geometry, the instance
   *  carrying it. Forwarded only while the Select tool is idle (no gesture
   *  armed, not read-only) so the app can name what the cursor is over in the
   *  tip's second line (docs/design/selection-path.md "The hover line"). */
  object?: bigint
  instance?: bigint
  /** The active tool's cursor-side explanation for why it cannot act on
   *  what is hovered (`Tool.hoverHint`) — Push/Pull over a component face
   *  outside its edit session. Shown as the chip's own line. */
  hint?: string
  /** The chip holds only `hint`: no snap is under the cursor, so no snap
   *  kind is named. */
  bare?: boolean
  /** A draw tool's drawing plane (`Tool.drawPlaneState`, view-die design
   *  §4): the snap dot's ring and the chip's plane word. Absent for a tool
   *  that draws on no plane. */
  plane?: InferencePlane
}

/** The drawing plane as the cursor cues show it: its pip and its hold. */
export interface InferencePlane {
  pip: PlanePip
  hold: DrawPlaneState['hold']
}

interface Props {
  /** WASM Scene — owns inference, sketches, objects */
  wasmScene: WasmScene
  /**
   * Viewport canvas background. Omitted (or `'editor-default'`) is
   * byte-identical to before this prop existed: `threeScene.background`
   * stays three's own `null`, and the flat `renderer.setClearColor` clear
   * color (theme-reactive, unchanged) does all the work. `'shop-gradient'`
   * opts into Shop Mode's warm/near-black gradient backdrop
   * (design_handoff_shop_mode/README.md Design Tokens' `--viewport-bg`) —
   * a `THREE.CanvasTexture` built from that CSS custom property
   * (`shopGradientBackground.ts`), rebuilt on mount and on every live theme
   * change the same way `originAxes`/`infiniteGrid`'s colors are. The only
   * caller today is `ShopApp.tsx`; the editor (`App.tsx`) never passes it.
   */
  background?: 'editor-default' | 'shop-gradient'
  /**
   * Read-only viewer mode (shop-mode playtest findings 1-2), default
   * `false` — the desktop editor never passes this, so every path below it
   * gates is byte-identical to before this prop existed. `true` (Shop Mode
   * only) makes the Select tool's drag-to-move gesture NEVER arm: a press
   * that lands on a node behaves exactly like a press on empty space (the
   * SAME code path a plain empty-space press already takes — a deferred
   * click-pick on release, or the Select marquee's own rubber-band drag,
   * neither of which ever calls into the kernel), and the annotation
   * offset/leader drag (which DOES commit a kernel mutation on release) is
   * skipped from arming at all. It also puts the Tape Measure tool into
   * measure-only mode (`TapeMeasureTool`'s `measureOnly` constructor flag) —
   * the readout still works, but no guide line/point is ever committed,
   * confirmation or not — and biases the Select tool's own tap-to-inspect
   * snap acquisition back to the unscaled (mouse-tuned) radius rather than
   * the coarse-pointer-widened one every other tool keeps (see
   * `dispatchSelectPick`'s call into `SnapService.resolve` and that
   * override parameter's own doc — shop-mode playtest finding 5).
   */
  readOnly?: boolean
  /**
   * Initial ground-grid/origin-axes visibility — both default `true`
   * (three's own `Object3D.visible` default, and the editor's own
   * unchanged behavior). Shop Mode passes `false` for both: every
   * design_handoff_shop_mode/README.md screenshot shows the model floating
   * on the plain gradient backdrop with no CAD grid or axis lines (a
   * "product photo" viewer, not the editor's drafting canvas) — and the
   * grid's ground plane is a large OPAQUE quad (`viewport/InfiniteGrid.ts`'s
   * module doc) that would otherwise sit in front of the `background=
   * 'shop-gradient'` texture and hide it at the app's usual 3/4 camera
   * angle. Applied ONCE at construction (inside this same mount effect,
   * alongside `originAxes`/`infiniteGrid` themselves) rather than via a
   * post-mount `ViewportApi.setGridVisible`/`setAxesVisible` call — a
   * post-mount call raced React StrictMode's dev-only double-invoke (mount →
   * cleanup → remount): a caller's OWN effect keyed on an unrelated prop
   * (e.g. `wasmScene`, stable across the remount) never re-fires for the
   * SECOND, actually-rendered Viewport instance, silently leaving its grid/
   * axes visible. A prop applied inside Viewport's own mount effect has no
   * such race — it's correct on every mount, StrictMode-doubled or not.
   */
  showGrid?: boolean
  showAxes?: boolean
  /** Called when tool name or snap kind changes (for status bar) */
  onStatusChange?: (toolName: string, snapKind: string | null) => void
  /** Called on every pointer move with the live inference-cursor info,
   * or null when there's no active snap. Screen-space coordinates only —
   * `App.tsx` positions the tooltip chip; this component does no DOM overlay
   * work itself. */
  onInferenceChange?: (info: InferenceInfo | null) => void
  /** Called after any scene mutation with new watertight state per object */
  onSceneChange?: (watertightMap: Map<bigint, boolean>, touchedObjectIds?: readonly bigint[]) => void
  /** Called when an error toast should be shown */
  onToast?: (message: string, code?: string) => void
  /** Run a long edit behind the busy card: shows `message`, waits for it to
   *  paint, then runs `work` (App's `runBusy`). Without it, `work` runs at once. */
  onBusy?: (message: string, work: () => void) => boolean | void
  /** Called when the active tool's live status-bar guidance changes.
   * `null` = the tool has no stage hint; the status bar falls back to the
   * palette's static tool description. */
  onToolHint?: (hint: string | null) => void
  /** Called when precision snapping (the Ctrl/Cmd+Alt chord held) turns on or
   * off, so the status bar can surface it the way it surfaces other modal
   * state. */
  onPrecisionChange?: (active: boolean) => void
  /** Active tool name from parent (undefined = parent doesn't control) */
  activeTool?: string
  /** Bumped by the parent on every EXPLICIT camera-tool selection so a
   * re-choice of an already-`activeTool`-valued entry (stale because the
   * real tool drifted out from under it — an internal auto-handoff or
   * Escape, see App.tsx's `activateTool`) still re-applies: included in
   * the tool-switch effect's dependency array below purely to force it to
   * re-run even when `activeTool` itself hasn't changed. */
  activeToolSeq?: number
  /**
   * Fired at the end of switchToolRef's single entry point on EVERY
   * invocation — not just ones the parent itself requested — with the tool
   * that just actually became active. This is what makes `activeTool`
   * truthful for the internal transitions `activeToolSeq` above works
   * around otherwise: Position Camera's auto-handoff to Look Around, any
   * camera tool's Escape-to-Select, and every other switchToolRef caller.
   * The parent's handler should skip the update when the name already
   * matches its current `activeTool` — both because that's a harmless no-op
   * (React already bails on an unchanged value) and because this callback
   * must never fight `activeToolSeq`'s forced-reapply purpose: it only
   * FOLLOWS what Viewport just did, it never itself requests a switch.
   */
  onInternalToolChange?: (toolName: string) => void
  /** Active context path. Empty = top level. */
  activeContext?: NodeRef[]
  /** Selected nodes (ordered; index 0 = primary). */
  selectedIds?: NodeRef[]
  /** Lit set for isolation rendering — null = top level. */
  activeLitSet?: Set<bigint> | null
  /** Lift an in-viewport selection up to the parent. `mode` is the Select
   * tool's modifier matrix (`selectModeFor`): replace / toggle (Shift) /
   * add (Ctrl/⌘/Option) / subtract (Shift + those). */
  onSelect?: (node: NodeRef | null, mode: SelectMode) => void
  /** Shop Mode only (shop-mode playtest): a HELD press on a clear face of a
   *  part while Tape Measure is active requests isolating that part. Driven
   *  from here (not a chrome-level long-press timer) because only the Viewport
   *  has the live press snap under Tape — a chrome timer would isolate a stale
   *  Select-tap node. The editor never passes this. */
  onIsolateRequest?: (node: NodeRef) => void
  /**
   * Fired immediately BEFORE `onSelect`, from the SAME Select-tool click
   * resolution (`handleSelect`) — the ordering is a contract (see the call
   * site's comment): an `onSelect` handler may stash-and-read this snap
   * for the same tap. Carries the raw pre-resolution `Snap` —
   * `onSelect` only ever reports the whole node the snap resolved UP to
   * (`resolveSelectableRef` collapses any face/edge/vertex snap on an
   * Object to that Object's NodeRef), so a caller that wants to know WHICH
   * face or edge was actually under the tap (Shop Mode's tap-to-inspect:
   * an edge's exact length, a face's bounding extent) needs the snap
   * itself — `snap.elementKind` ("vertex" | "edge" | "face" | …) plus
   * `snap.object`/`snap.element` name it. `null` for a miss, same as
   * `onSelect`'s `node`. Undefined for every other `onSelect` call site
   * (drag-move auto-select, marquee, outliner clicks, …) — those have no
   * single corresponding tap snap to report. */
  onSelectSnap?: (snap: Snap | null) => void
  /** Lift a multi-entry selection (marquee, Select All, Invert Selection)
   * up to the parent: nodes, and at the model level the shown guides and
   * annotations too. `mode` as for `onSelect`, read off the marquee's press. */
  onSelectMany?: (items: SelItem[], mode: SelectMode) => void
  /** Lift a construction-guide pick to the parent, combined with the
   * selection as `mode` says (omitted: replace); `null` deselects every
   * guide. */
  onSelectGuide?: (id: bigint | null, mode?: SelectMode) => void
  /** The selected guides, reflected into the renderer highlight. A lone
   * guide (no node selected) is also Move's and Rotate's guide target. */
  selectedGuides?: readonly bigint[]
  /** Lift an annotation (dimension/leader-text) pick to the parent, as
   * `onSelectGuide` does (docs/design/dimensions-text.md). */
  onSelectAnnotation?: (id: bigint | null, mode?: SelectMode) => void
  /** The selected annotations, reflected into the renderer highlight. */
  selectedAnnotations?: readonly bigint[]
  /**
   * Requests the parent open the in-viewport text editor (`AnnotationEditor`,
   * the `InferenceTooltip` DOM-positioning pattern): a double-click on an
   * existing annotation (`id` set — editing its text/override), or the Text
   * tool's second click (`id` null — a brand-new leader, placed but not yet
   * worded). The parent renders the editor at `screenX`/`screenY`, prefilled
   * with `initialText`, and on commit/cancel calls back through
   * `ViewportApi.commitAnnotationEditorText`/`cancelAnnotationEditor` — this
   * component tracks WHICH annotation (or pending new leader) the edit
   * applies to internally, so the parent only ever passes text through.
   */
  onOpenAnnotationEditor?: (info: {
    id: bigint | null
    screenX: number
    screenY: number
    initialText: string
    placeholder: string
  }) => void
  /** The open editor's target is gone (a document load): close it. */
  onCloseAnnotationEditor?: () => void
  /** Request entering a node's editing context (double-click). */
  onEnterContext?: (node: NodeRef) => void
  /** Request popping one level off the context path (Esc). */
  onExitContext?: () => void
  /** View-only isolation changed: how many objects are shown, or null when
   *  isolation ended (`ViewportApi.isolate` / `clearIsolation`, Escape, a
   *  document change that removed every target). */
  onIsolationChange?: (shown: number | null) => void
  /** View ▸ Hide Rest of Model. Off unless the shell passes it (Shop Mode does not). */
  hideRestOfModel?: boolean
  /** Hide Rest of Model changed what is hidden: push `getEffectiveHiddenIds`
   *  to the kernel. */
  onHiddenRestChange?: () => void
  /** The isolation's targets changed: the targets now isolated, or null when
   *  isolation ended. Called at every change of the viewport's isolation
   *  state (`createIsolationController`), so a mirror of it never goes
   *  stale — the app mirrors it into the Scene for the bus's
   *  `hew.view.hidden`. */
  onIsolationTargetsChange?: (targets: IsolationTarget[] | null) => void
  /** Request clearing the WHOLE context path back to the top level — the
   *  undo/redo reconcile uses this when the kernel reports an explode
   *  session re-opened by a history step while the app still stands inside
   *  a K1/K2 context (the session/context mutual-exclusion invariant,
   *  enforced across history boundaries too). */
  onExitAllContexts?: () => void
  /**
   * Fired whenever the open session STACK changes: a frame opened, closed,
   * or the whole stack resynced across an undo/redo boundary
   * (docs/design/group-session.md) — outermost frame first, empty when
   * nothing is open. Each frame carries the NodeRef the user entered (a
   * group, or a component instance — always innermost) plus its display
   * label, resolved by the viewport since a session hides its own node (its
   * name is unreadable through the ordinary `group_name`/`instance_name`
   * queries once hidden) — captured before hiding, or resolved through the
   * kernel's own hidden-safe escape hatch for a component frame. The parent
   * uses this for menu gating (Make Group/Make Component/Place Copy/Import/
   * 3D Text refuse only while the INNERMOST frame is a component; whole-
   * model rescale refuses while ANY frame is open) and for the breadcrumb/
   * "editing" chips; the viewport itself owns scoping/dimming, since those
   * need no cross-render state the parent has to hold.
   */
  onSessionChange?: (frames: { node: NodeRef; label: string }[]) => void
  /** Fired after any document change so the parent can refresh the tree. */
  onDocumentChanged?: () => void
  /** Fired whenever the section plane's existence/active state actually
   * changes (place, offset-commit, toggle, delete, or a fresh document
   * clearing it) — NOT on every pointer move of a live offset-drag preview,
   * which never changes existence/active. The parent re-derives its
   * View ▸ Section Cut check state from `getSectionState()` in response,
   * rather than tracking a shadow boolean that could drift from the section
   * manager's real state (D3, section-plane-polish). */
  onSectionChanged?: () => void
  /** Fired ~250 ms after the camera last moved (any OrbitControls change:
   * drag, wheel, keyboard, or a programmatic re-pose that goes through the
   * controls). Scenes drift detection keys off this (docs/design/scenes.md
   * §5 "Active + drift") instead of polling. */
  onCameraSettled?: () => void
  /** Fired after a SUCCESSFUL undo/redo, from the one code path every
   * entry point shares (menu, palette, and the viewport's own Cmd+Z/Cmd+
   * Shift+Z all funnel into runUndo/runRedo). Undo/redo can change state
   * that plain document changes cannot — e.g. restore a deleted tag's
   * registry entry — so the parent reconciles view state (tag visibility)
   * here rather than per entry point. */
  onHistoryChanged?: () => void
  /** Populated by the viewport with imperative commands the parent can call. */
  apiRef?: React.MutableRefObject<ViewportApi | null>
  /** Called with the live measurement text from tools that support VCB entry.
   *  `frozen` (Tape Measure only, tape-measure-rework part 1) is true when
   *  `text` is a finished reading kept on screen for reference rather than a
   *  live typed buffer — every other tool's callback never passes it. */
  onMeasurement?: OnMeasurement
  /** Fired when the Tape Measure tool arms a "resize the model?" confirmation
   *  (design tool-parity §3): the parent renders the confirmation modal and
   *  resolves it via `ViewportApi.confirmPendingRescale` /
   *  `cancelPendingRescale`. */
  onRescaleArmed?: (info: RescaleConfirmInfo) => void
  /** Fired when that request ends for any reason (answered, Undo or Redo,
   *  the tool put away): the parent closes its confirmation. */
  onRescaleDismissed?: () => void
  /** Fired when the Tape Measure places a guide, so the parent can turn
   *  hidden guides back on. */
  onGuidePlaced?: () => void
  /** Fired when a pointer-drag camera navigation (orbit/pan/dolly-drag via
   * OrbitControls) starts (true) / ends (false) —; App.tsx fades the
   * contextual dock out while active. Wheel dollies are deliberately NOT
   * reported: OrbitControls fires an immediate 'start'+'end' pair per wheel
   * tick, which would blink the dock on every scroll. */
  onCameraDragChange?: (active: boolean) => void
  /** Fired on a hover TRANSITION (true when the cursor is aimed at a live
   * sketch's extrudable region, false when it leaves) —, "sketches
   * are first-class interactable" contextual-dock half. Only polled while
   * selection is empty and no camera-drag/tool-drag/button-down is in
   * flight; throttled via `SketchHoverGate` so the underlying wasm ray-cast
   * runs at most once per ~100ms regardless of mousemove frequency. App.tsx
   * feeds this into `ContextualDock` so an idle cursor over a sketch
   * previews the Push/Pull verb instead of the empty-selection draw row. */
  onHoverSketchRegionChange?: (hovering: boolean) => void
  /** Currently selected material id for the Paint tool. `u64::MAX` =
   *  default / unpaint. The viewport keeps a stable ref so a paint tool
   *  instantiated inside the effect always sees the latest value. */
  currentMaterialId?: bigint
  /** Fired whenever the active projection changes (mount, and every
   * `toggleProjection` call) — the parent's Camera ▸ Parallel Projection
   * checkbox state derives from this rather than polling `getProjection`
   * (docs/design/camera.md §1). */
  onProjectionChange?: (projection: Projection) => void
  /**
   * Fired when a Viewport-internal ONE-SHOT gesture finishes and the tool
   * should spring back to Select without the parent having initiated the
   * change — currently just Zoom Window (design §3: "springs back to
   * Select", the drag-to-move one-shot's precedent, but that one never
   * actually LEAVES Select at the app-tool-state level the way Zoom Window
   * does, so this callback is what closes that gap). The parent should treat
   * this exactly like a user clicking Select in the rail/menu.
   */
  onToolReverted?: () => void
  /** Fired when Paint's Alt-click eyedropper samples a face — the parent
   *  makes the sampled id current (`setCurrentMaterialId`), so the palette
   *  selection follows exactly like picking the swatch directly. */
  onSampleMaterial?: (id: bigint) => void
  /** A paint changed what linked copies show (the linked-copy notice). */
  onLinkedPaint?: (paint: LinkedPaint) => void
  /** A tool changed a shape through one copy's placement. */
  onSharedShapeEdit?: (instance: bigint) => void
  /**
   * Fly (docs/design/fly-navigation.md §4): fired whenever the flight state
   * changes — engaged by a right-button hold, latched on from Camera ▸ Fly,
   * released, or the wheel changing the speed — so the parent can show the
   * movement-key hint in the status bar, the speed in the Measurements box,
   * and the Camera ▸ Fly check mark. `mode` is `'off'` between flights.
   */
  onFlyChange?: (state: FlyState) => void
  /**
   * Tape Measure's fixed gesture points (shop-mode playtest finding 3) — see
   * `TapeMeasureTool`'s `OnGesturePoint` doc. Optional and additive; the
   * editor never subscribes. Shop Mode uses this to render persistent
   * world-anchored terracotta markers + a connecting segment (its touch
   * flow has no continuous hover to drive the editor's own cursor-following
   * dashed preview line).
   */
  onTapeMeasurePoints?: (points: readonly [number, number, number][]) => void
}

/** Imperative handle the viewport exposes to the parent. */
/** One of the seven SketchUp-style standard camera framings. */
export type StandardView = 'top' | 'bottom' | 'front' | 'back' | 'left' | 'right' | 'iso'

/**
 * A hair of tilt off the ±Z pole for Top/Bottom (≈0.06°, visually imperceptible).
 * Looking *exactly* straight down with world-up +Z is gimbal-degenerate (the
 * look direction is parallel to up), which both breaks the view's roll and — the
 * real problem — would force a horizontal up, so orbiting from a top view pivots
 * around the wrong axis. Nudging the eye a touch off the pole lets every view
 * keep world-up +Z, so orbit always pivots around Z (natural in a Z-up world).
 *
 * The same constant also floors FREE orbit via the OrbitControls polar-angle
 * clamp (see the controls setup): near-pole poses are ill-conditioned (basis
 * roll amplifies position jitter into whole-frame shimmer), and the safe
 * margin for the baked views and for orbiting must be one value so they
 * can't drift apart.
 */
const POLE_TILT = 0.001
/** The default for an id-list prop left unset: one shared empty list, so
 *  the effects that read it do not run again on every render. */
const NO_IDS: readonly bigint[] = []

/** The camera tweens' ease: cubic in-out. */
function easeCameraTween(t: number): number {
  return t < 0.5 ? 4 * t * t * t : 1 - Math.pow(-2 * t + 2, 3) / 2
}

/**
 * Eye direction (target→camera) for each standard view, in the Z-up world (X
 * red, Y green, Z blue). Every view keeps world-up +Z (see {@link POLE_TILT});
 * Iso is the SketchUp front-right-top corner.
 */
const STANDARD_VIEWS: Record<StandardView, { eye: [number, number, number] }> = {
  top:    { eye: [0, -POLE_TILT, 1] },
  bottom: { eye: [0, -POLE_TILT, -1] },
  front:  { eye: [0, -1, 0] },
  back:   { eye: [0, 1, 0] },
  right:  { eye: [1, 0, 0] },
  left:   { eye: [-1, 0, 0] },
  iso:    { eye: [1, -1, 1] },
}

/**
 * Fly's engagement (docs/design/fly-navigation.md §3.1, §10): `'hold'` while
 * the right mouse button is down on the canvas, `'latched'` while
 * Camera ▸ Fly is on (a hold inside a latched flight reports `'hold'`),
 * `'off'` otherwise. `speedText` is the Measurements-box readout of the
 * session base speed (`2 m/s`), empty when off. `locked` is true while the
 * cursor is hidden and frozen for the flight (`flyCursorLock.ts`), so the
 * mouse or a trackpad finger looks with no button held; `canLock` is true
 * when a lock could be acquired at all (false on an older shell or a
 * platform without one), which decides whether the latched hint says to
 * click the view to look or to scroll.
 */
export type FlyMode = 'off' | 'hold' | 'latched'
export interface FlyState {
  mode: FlyMode
  speedText: string
  locked: boolean
  canLock: boolean
}

export interface ViewportApi {
  /** Combine two or more nodes — plain solids or whole groups (0=union,
   * 1=subtract the first minus the union of the rest, 2=intersect). Returns the result root (a single object,
   * or a result group when the result has disjoint pieces); `null` on a
   * refused op that left the document **completely** untouched (already
   * toasted) — this is only ever true when nothing at all committed yet.
   * `'mutated-failed'` is a THIRD outcome, distinct from both: a component
   * instance operand needed auto-exploding first (`explodeInstanceOperand`
   * via `runBooleanCore` — make_unique/explode_instance/group_nodes), and
   * SOME step of that committed a real document mutation before something
   * downstream failed — whether that's a later auto-explode sub-step (the
   * other operand, or this same operand's own explode/group step), or the
   * retried boolean itself. The document is left holding whatever exists at
   * the point of failure (exploded pieces for an operand that finished,
   * or the still-present-but-now-unique instance for one that didn't) — the
   * caller must treat this like a mutation (bump its own revision counter)
   * even though there is no single result node; the surviving pieces' new
   * selection is already pushed via `onSelectMany` and an honest recovery
   * toast (naming what committed, what failed, and exactly how many undo
   * steps restore the pre-explode state) is already shown before this
   * returns. */
  runBoolean: (op: number, nodes: NodeRef[], scope?: 'all' | 'one') => NodeRef | null | 'mutated-failed'
  /** Triangles drawn for these nodes (a group counts its members): how
   *  large a boolean's operands are, read from the meshes already built. */
  operandTriangles: (nodes: NodeRef[]) => number
  /** Group the given nodes into a merge group. */
  runGroup: (nodes: NodeRef[]) => bigint | null
  /** Dissolve groups, all in one history step. */
  runUngroup: (groupIds: bigint[]) => void
  /**
   * Move `nodes` into `group` (a live group), or out to the top level
   * (`group: undefined`) — the Outliner drag-and-drop. Returns whether it
   * succeeded; a typed refusal (GroupCycle, ExplodeSessionScope, …)
   * already toasted and left the document untouched.
   */
  runReparent: (nodes: NodeRef[], group: bigint | undefined) => boolean
  /** Delete whole tree nodes (Object/Group/Instance), undoably, together
   *  with any construction guides and annotations listed beside them: one
   *  Undo step for the whole selection. `cut` is Cut's delete: a linked set
   *  it leaves with one copy keeps that copy a placement, so pasting the cut
   *  copy back rejoins the set. */
  runDelete: (nodes: NodeRef[], guides?: readonly bigint[], annotations?: readonly bigint[], options?: { cut?: boolean }) => void
  /** Fold a sibling selection into a component + identity instance. Returns the instance handle. */
  runMakeComponent: (nodes: NodeRef[]) => bigint | null
  /** Place a second instance of the given instance's definition, offset slightly. */
  runPlaceInstance: (instanceId: bigint) => bigint | null
  /** Explode instances into independent world objects, all in one history step. Returns their handles, or null on error. */
  runExplodeInstance: (instanceIds: bigint[]) => bigint[] | null
  /** Detach an instance onto a private copy of its definition. Returns the new component handle. */
  runMakeUnique: (instanceId: bigint) => bigint | null
  /** Object ▸ Flip Along: mirror `nodes` in place across the plane through
   *  their bounding box center whose normal is world axis `axis`. Selects
   *  and returns the flipped nodes, or null on a refusal (toasted). */
  runFlipAlong?: (nodes: NodeRef[], axis: 0 | 1 | 2) => NodeRef[] | null
  /**
   * Open an explode session on `instanceId` — bakes its definition's
   * members into world-owned geometry so the ordinary, unmodified tool set
   * can edit them. Returns whether it succeeded (a toast already reported a
   * typed refusal). The ordinary double-click gesture goes through its own
   * open+fallback path instead (silently falling back to the K1/K2 instance
   * context on `ExplodeSessionPoseUnsupported`); this is for direct callers
   * (the test harness) that want the raw open/refuse outcome.
   */
  runOpenExplodeSession: (instanceId: bigint) => boolean
  /**
   * Open an explode session on `instanceId`, silently falling back to a
   * K1/K2 `onEnterContext(fallback)` push on the two refusals the design
   * treats as "this instance doesn't get a session" rather than an error
   * (`ExplodeSessionPoseUnsupported`/`ExplodeSessionGroupedInstance`) — the
   * same fallback the ordinary viewport double-click gesture uses,
   * exposed for the entry-convergence helper (`App.tsx`) so the Outliner/
   * dock entry paths get identical fallback behavior. Any other refusal
   * toasts and enters nothing. Returns whether the instance was entered
   * (a session or the fallback), else the refusal's name.
   */
  runOpenExplodeSessionOrFallback: (instanceId: bigint, fallback: NodeRef) => EnterOutcome
  /** Close the open explode session, folding edits back into the
   *  definition. A no-op (returns `false`) if none is open. */
  runCloseExplodeSession: () => boolean
  /** The instance an open explode session was entered through,
   *  or `null` if none is open. */
  explodeSessionInstance: () => bigint | null
  /**
   * Open a GROUP session on `groupId` — the ungroup posture
   * (docs/design/group-session.md): direct members surface to the world
   * top level so the ordinary tool set edits them unmodified. Returns
   * whether it succeeded, else the refusal's name (a toast already
   * reported a typed refusal, e.g.
   * `ExplodeSessionNestedGroup`/`ExplodeSessionOpen`). Unlike an instance
   * entry, a group entry has no silent fallback — every refusal toasts.
   */
  runOpenGroupSession: (groupId: bigint) => EnterOutcome
  /** Close the open GROUP session (the innermost frame must be one),
   *  re-homing survivors and folding in mid-session creations. A no-op
   *  (returns `false`) if the innermost frame isn't a group session. */
  runCloseGroupSession: () => boolean
  /** Close the INNERMOST open session frame, whichever kind it is — the
   *  Escape / double-click-outside gesture, and the entry-convergence
   *  helper's own "close frames below the divergence" step. A no-op
   *  (returns `false`) if the stack is empty. */
  runCloseInnermostSession: () => boolean
  /** The current session stack, outermost first — mirrors the kernel's own
   *  `session_stack()`. Empty when nothing is open. The entry-convergence
   *  helper diffs against this to find the common prefix it can leave
   *  open. */
  sessionStack: () => NodeRef[]
  /** Whether the active tool has an armed, in-progress gesture that Escape's
   *  own refusal posture already protects (`toolHasArmedGesture` — a
   *  Move/Rotate/Scale/PushPull/Offset drag, a Follow Me sweep, a draw
   *  tool's anchored chain, Slice's plane lock, Tape Measure's pending
   *  rescale confirmation, …). App-side session-close paths that don't run
   *  through the viewport's own Escape/double-click-outside handling
   *  (breadcrumb crumb clicks, the Model crumb, `enterNode`'s entry-
   *  convergence close loop — finding 3, adversarial review) consult this
   *  FIRST and no-op while it's true, matching Escape exactly: re-homing
   *  session state out from under an armed gesture would either fold
   *  geometry back while the gesture still holds stale handles, or silently
   *  retarget the gesture's eventual commit via the shallower context this
   *  would push. */
  hasArmedGesture: () => boolean
  /** Ask the active tool to settle a retype-window-only chain before a
   *  context change; see `Tool.settleForContextChange`. */
  settleForContextChange?: () => boolean
  /**
   * The innermost open session frame's current direct-member scope (any
   * node kind — a group frame's members can be objects, nested groups, or
   * instances; a component frame's are always plain objects), or `null`
   * when no session is open. The Outliner's synthetic session-header row
   * nests these underneath it, generalizing the single-instance "explode
   * session member list" it rendered before groups existed.
   */
  sessionMembers: () => NodeRef[] | null
  /** Resolve a pending Tape Measure "resize the model?"/"resize in
   *  context?" confirmation (design tool-parity §3; group-session.md's
   *  scoped-rescale phase): apply the armed `rescale_document` (`scoped`
   *  false) or `rescale_session` (`scoped` true, anchored at the arm's
   *  measured point) call and refresh the scene. `scoped`/`scopeLabel` are
   *  App's `handleRescaleArmed` decision, threaded straight through so this
   *  call can never disagree with what the dialog told the user it would
   *  do. A no-op if the active tool isn't (still) the Tape Measure tool with
   *  a pending confirmation. */
  confirmPendingRescale: (scoped: boolean, scopeLabel: string | null) => void
  /** Decline a pending rescale confirmation: falls through to the normal
   *  guide-point commit the typed distance would have produced without the
   *  arm. A no-op under the same conditions as `confirmPendingRescale`. */
  cancelPendingRescale: () => void
  /**
   * Arms a one-shot 3D Text placement tool (docs/design/3d-text.md) with
   * the dialog's already-resolved glyph geometry — the ghost follows the
   * cursor on whatever face/ground/axis-locked plane the draw-tool rules
   * resolve; a click commits the whole placement (gesture, extrusion, and
   * component fold) as one undo step.
   */
  armTextPlacement: (placement: TextPlacement) => void
  /**
   * Arms the one-shot library-item placement tool: the item's pre-built
   * ghost rides the inference snap (Move parity) with its origin pinned to
   * the snap point; a click commits ONE `insert_item` (lossless graft, one
   * undo step) and the tool retires back to Select with the created roots
   * selected. `onDone` fires exactly once — placed, user-cancelled (Esc),
   * or displaced by another tool — so the caller can clear its
   * "Inserting…" chrome.
   */
  armLibraryPlacement: (
    placement: LibraryPlacement,
    onDone?: (placed: boolean) => void,
  ) => void
  /**
   * Arms Place Image (`PlaceImageTool`): the picture's ghost rides the
   * cursor on the hovered face or the ground; a click fixes one corner, a
   * second click (or a typed width + Enter) commits ONE `place_image` (one
   * undo step) and the tool retires to Select with the new instance
   * selected. `at` (client pixels — a drop point) shows the ghost there
   * straight away. `texture` in `placement` may be null: the Viewport
   * loads the picture for the ghost itself. `onDone` fires exactly once.
   */
  armImagePlacement: (
    placement: Omit<ImagePlacement, 'texture'>,
    at?: { clientX: number; clientY: number },
    onDone?: (placed: boolean) => void,
  ) => void
  /**
   * Drop the shared `SnapService`'s held sticky snap (shop-mode playtest
   * finding 5 — see `SnapService.clearHold`'s own doc for why touch's
   * discrete tap stream needs this where continuous mouse hover doesn't).
   * Shop Mode calls this once a tap has fully resolved (after `onSelect`/
   * `onSelectSnap` fire) so the NEXT tap starts from a clean slate. A no-op
   * seam for the editor — nothing there calls it.
   */
  clearSnapHold: () => void
  /**
   * Fly (docs/design/fly-navigation.md §10): turn the LATCHED fly mode on or
   * off — Camera ▸ Fly / the palette's "Fly". A hold (right button) still
   * works inside a latched flight; Escape latches off. Refused under
   * `readOnly` (Shop Mode has no keyboard).
   */
  setFlyLatched: (on: boolean) => void
  /** Whether a library, image or 3D-text placement is waiting for its click.
   * It runs without a rail tool of its own, so App asks before treating a
   * click on the highlighted tool as nothing to do. */
  placementArmed: () => boolean
  toggleFlyLatched: () => void
  /** The current flight state — what the last `onFlyChange` reported. */
  getFlyState: () => FlyState
  /**
   * Call after a `scene.load()` to rebuild all viewport-side caches and
   * propagate the new watertight state / docRev to the parent.  Mirrors the
   * same path that undo/redo use (`handleSceneRefresh` + `refreshAllSketches`).
   */
  notifyLoaded: () => void
  /**
   * Re-tessellate + re-render after a mutation made *outside* a tool (the
   * `__hew_test` harness commits kernel ops directly). Mirrors what a tool commit
   * runs internally — `handleSceneRefresh` (re-tessellate + propagate watertight
   * state + reconcile + schedule a frame) plus `refreshAllSketches`. Without it
   * harness geometry exists in the kernel but never reaches the GPU.
   */
  refreshScene: () => void
  /** Re-color the selected edges after a lock changed (Lock, Unlock, undo,
   *  redo, Make Unique): nothing else about the scene did. */
  refreshSelectionColors?: () => void
  /**
   * Rebuild the drafting lines and region fills alone (`refreshAllSketches`)
   * and draw a frame: what a visibility change needs, since a sketch hides
   * with its own tags and its group's without any geometry changing.
   */
  refreshSketches: () => void
  /**
   * Re-derive the open session stack's scope and labels from the live
   * document and push them up via `onSessionChange` if they changed. Every
   * commit already does this through `refreshScene`; a panel mutation that
   * skips the re-tessellation (a rename) calls it directly, so the
   * "Editing …" breadcrumb follows a renamed component definition or
   * instance. A no-op push when nothing changed.
   */
  refreshSessionScope: () => void
  /**
   * Apply a committed palette-opacity edit to the already-built scene.
   * Palette alpha is live render state, not baked geometry (the kernel's
   * `set_material_alpha` returns an empty change for the same reason), so
   * this updates the built THREE materials in place and re-renders — no
   * re-tessellation, unlike `refreshScene`. Also fires the document-changed
   * bookkeeping (docRev, dirty marking, undo-button state) a commit needs.
   */
  syncMaterialOpacity: () => void
  /**
   * True while the active tool is capturing raw keyboard input (mid-VCB entry),
   * so the global Delete/Backspace handler must not steal the key (Backspace
   * edits the typed buffer). False for non-capturing tools (e.g. Select).
   * Pass the pending key to honor a tool's per-key capture (Tool.capturesKey)
   * — Move's armed array window owns its buffer keys but never Space.
   */
  isCapturingInput: (key?: string, code?: string, shiftKey?: boolean) => boolean
  /**
   * The document changed: tell the active tool, which ends a post-commit
   * retype window that another write made stale (lost-actions D37 b). The
   * other direction from the `onDocumentChanged` prop.
   */
  documentChanged: () => void
  /** Trigger scene undo (same as Cmd/Ctrl+Z keyboard shortcut). */
  runUndo: () => void
  /** Trigger scene redo (same as Shift+Cmd/Ctrl+Z keyboard shortcut). */
  runRedo: () => void
  /**
   * Frame all rendered geometry into view (View → Zoom Extents).
   * Computes the world bounding box of objectsGroup + instancesGroup,
   * re-targets the orbit camera to the box center, and dolly-zooms so
   * the box fits the vertical FOV with a 1.2× margin. No-op when the
   * scene is empty. Idempotent — safe to call multiple times.
   */
  zoomExtents: () => void
  /**
   * Frame an explicit world-space AABB (`min`/`max` corners) into view — the
   * same fit-distance/view-limit math `zoomExtents` runs, just against a
   * caller-supplied box instead of the whole rendered scene. Added for Shop
   * Mode's double-tap-to-zoom (frame the tapped object's bounds, from
   * `objectBounds.worldBoundsForSelection`) without duplicating that math
   * outside the viewport or teaching `zoomExtents` about a single-object
   * mode. A degenerate (zero-volume) box is still framed — unlike
   * `zoomExtents`'s empty-scene no-op, a single point is a legitimate
   * target here (e.g. a thin sketch edge). The box fits in the part of the
   * viewport the framing inset leaves uncovered (`setFramingInset`).
   */
  zoomToWorldBounds: (min: [number, number, number], max: [number, number, number]) => void
  /**
   * Model Health's rim overlay: draw the rims of the listed objects (and the
   * current finding's rim brighter) over the model, or `null` to clear it.
   * Reads rim geometry from the live document, so it is re-sent on every
   * document change while the Model Health window is open.
   */
  setHealthOverlay: (overlay: HealthOverlay | null) => void
  /**
   * Reposition the orbit camera to a standard axis-aligned or isometric view
   * (Camera ▸ Standard Views). Only Iso re-frames the scene; the six axis
   * views turn the camera about the current target, keeping the distance and
   * the orthographic zoom. The current projection is retained. No model geometry changes.
   */
  setStandardView: (view: StandardView) => void
  /**
   * Turn the camera to look along `eye` (target to camera) about the current
   * orbit target, keeping distance and orthographic zoom, up +Z (the view
   * die, docs/design/view-die.md §2.3). Never re-frames. `tween` (default
   * true) eases over 200 ms through `tweenCameraState`; reduced motion is
   * instant. An eye within the pole tilt of ±Z gets the standard pole tilt.
   */
  setViewDirection: (eye: [number, number, number], opts?: { tween?: boolean }) => void
  /**
   * Orbit by a screen-space drag delta in css px, through OrbitControls'
   * own rotate path (a die drag). Pair with `endOrbitDrag`.
   */
  orbitDrag: (dxPx: number, dyPx: number) => void
  /** Ends a die-driven orbit drag started by `orbitDrag` (idempotent). */
  endOrbitDrag: () => void
  /** True under a walkthrough tool, where `orbitDrag` cannot turn the view. */
  orbitBlocked: () => boolean
  /**
   * Subscribe to the live camera orientation (`[x, y, z, w]`, camera to
   * world). Called once at subscription and then after every rendered
   * frame in which the orientation changed.
   */
  subscribeCameraOrientation: (cb: (q: [number, number, number, number]) => void) => () => void
  /**
   * Pin the camera to an explicit pose ( `__hew_test.setCamera`): position,
   * orbit target, up, vertical FOV (deg). Deterministic framing for E2E / pixel
   * tests; mirrors the recorded `camera` input shape and  `PINNED_CAMERA`.
   *
   * `projection` defaults to `'perspective'` — `__hew_test`'s only caller
   * (`harness.ts`) never passes it, preserving that path's original
   * "always forces perspective" behavior exactly. `hew.view.camera`'s live
   * bridge (`app/src/api/liveBridge.ts`) is the one caller that passes
   * `'parallel'` explicitly, for a camera spec whose `projection` says so.
   */
  setCamera: (
    position: [number, number, number],
    target: [number, number, number],
    up: [number, number, number],
    fovDeg: number,
    projection?: Projection,
  ) => void
  /**
   * Render the scene at the current camera and read the framebuffer back
   * (RGBA8, rows bottom-up per GL convention). Drives `__hew_test`
   * frame-stability probes: consecutive captures at near-identical camera
   * poses must differ only where the scene legitimately moved — a spray of
   * high-contrast per-pixel flips is depth-test instability (the edge-shimmer
   * defect). Renders synchronously because the drawing buffer is not
   * preserved after the frame is composited, so pixels must be read in the
   * same task as the draw. `width`/`height` are the drawing buffer's device
   * pixels; `cssWidth`/`cssHeight` are the canvas's CSS size, which
   * `worldToScreen` measures in — their ratio is the renderer's pixel ratio.
   */
  captureFrame: () => { width: number; height: number; cssWidth: number; cssHeight: number; pixels: Uint8Array }

  /**
   * Print pass (docs/design/printing.md §7): render each requested page with
   * its own camera into an offscreen target at page resolution and return
   * one encoded Blob per page. The live scene is reshaped for the pass
   * (`SceneRenderer.beginPrintPass`) and restored afterwards; the viewport
   * itself is untouched. Rejects if the WebGL context is lost.
   */
  renderPrintPages: (pages: PrintPageRequest[], opts: PrintRenderOptions, onProgress?: (done: number, total: number) => void) => Promise<Blob[]>
  /**
   * The current view for a Scaled print: unit view direction (eye → target),
   * up, the orbit target, projection, and the live parallel frustum size
   * (meters, full width/height) for the "Current view" extent.
   */
  getPrintView: () => {
    dir: [number, number, number]
    up: [number, number, number]
    target: [number, number, number]
    projection: 'perspective' | 'parallel'
    orthoSize: { w: number; h: number }
    aspect: number
  }
  /** Projected extent of the visible model (or a Selection subset) on the
   * view plane of `dir`/`up` — see `computeViewPlaneExtent`. */
  computePrintExtent: (
    dir: [number, number, number],
    up: [number, number, number],
    opts: {
      includeSketches: boolean
      includeAnnotations: boolean
      restrictTo: { objects: Set<bigint>; instances: Set<bigint> } | null
      /** A Scene's resolved hidden sets (authoritative) for the measure. */
      hiddenOverride?: { objects: bigint[]; instances: bigint[] } | null
    },
  ) => ViewPlaneExtent
  /** Selected object / instance ids as the renderer knows them. */
  getSelectedIds: () => { objects: bigint[]; instances: bigint[] }
  /** The hidden leaf ids the app pushed (eye-hidden ∪ tag-hidden) — never
   *  including what isolation hides on top. */
  getHiddenIds: () => { objects: bigint[]; instances: bigint[] }
  /** What is really hidden right now: `getHiddenIds` plus everything outside
   *  the isolated set and what Hide Rest of Model hides. The app hands THIS
   *  to the kernel's inference-hide. */
  getEffectiveHiddenIds: () => { objects: bigint[]; instances: bigint[] }
  /**
   * View-only isolation (docs/design/import-health.md, "Isolation"): show
   * just `targets`. Everything else is hidden — not drawn, not picked,
   * hovered, marqueed or snapped to — except the rest of a containing group
   * or component instance, which draws faded as context (and is just as
   * unpickable). Replaces any isolation already on. Frames the isolated set
   * unless `opts.frame` is false. Never a document change: no undo entry,
   * nothing saved, no `docRev`, the Outliner's eyes untouched. Returns the
   * number of objects shown (0 and no isolation when no target exists).
   */
  isolate: (targets: IsolationTarget[], opts?: { frame?: boolean }) => number
  /** End isolation (Show everything). A no-op when none is active. */
  clearIsolation: () => void
  /** How many pixels on the viewport's right and left a window covers (the
   *  Make Solid wizard, the Model Health window), so framing an isolated set
   *  or a box fits it in the part left visible; 0 when nothing covers a side. */
  setFramingInset: (rightPx: number, leftPx?: number) => void
  /** Re-resolve the isolation after a document change: drop targets that no
   *  longer exist (clearing it when none are left) and re-hide anything new.
   *  Returns whether anything changed; when not, nothing was re-applied. */
  refreshIsolation: () => boolean
  /** The live isolation targets, or null when nothing is isolated. */
  getIsolation: () => IsolationTarget[] | null
  /** Annotation line work + labels in world space (vector prints). */
  collectAnnotationDrawing: () => AnnotationDrawing

  /**
   * Project a world point to canvas-relative CSS pixels (origin top-left) at
   * the current camera. `behind` is true when the point is behind the camera
   * (the x/y are then meaningless). Test-only: lets a pointer-driven E2E
   * (e.g. the Scale gizmo's grip-grab) target a grip's exact screen position
   * robustly, instead of hard-coding pixels read off a screenshot.
   */
  worldToScreen: (world: [number, number, number]) => { x: number; y: number; behind: boolean }

  /** Test-only: the drawing-plane cue as the cue layer shows it right now
   *  (`DrawPlaneCueLayer.current`: a face outline or the small patch), or
   *  null when none shows. */
  getDrawPlaneCue: () => { kind: 'outline' | 'patch'; normal: [number, number, number]; through: [number, number, number]; held: boolean } | null
  /** The face cue drawn right now (`FaceCueLayer.current`), or null. */
  getFaceCue: () => FaceCueShown | null

  /**
   * The active tool's drawing-plane state (`Tool.drawPlaneState`, the
   * view-die design §3.4): the plane the next click or the gesture under way
   * uses, its pip, its hold, and the hover. Null for a tool that draws on no
   * plane. Read from the tool, never from the cue layer, so a lock made by a
   * pip click shows while the pointer is still on the pip.
   */
  getDrawPlaneState: () => DrawPlaneState | null

  /**
   * A pip click (view-die design §3.3), the mouse form of the plane keys:
   * red, green and blue reach the active tool's arrow-key handler exactly
   * as →, ← and ↑ do at the tool's current stage (lock or release while
   * idle, releasing a Shift pin first; the stage's own arrow meaning during
   * a gesture). A click on the pip of the active Shift pin releases it. The
   * custom pip toggles the Shift pin as a Shift press would. Does nothing
   * for a disabled pip (`pipEnabled`) or a tool that draws on no plane.
   * Takes no keyboard focus and never ends a gesture.
   */
  pipClick: (pip: PlanePip) => void

  /**
   * Whether a pip click does anything right now: false for every pip with a
   * tool that draws on no plane; for the custom pip, true only while idle
   * with a custom plane tracked under the cursor or pinned.
   */
  pipEnabled: (pip: PlanePip) => boolean

  /**
   * Whether a click on `pip` would release the held plane right now — the
   * pip tooltip starts with "Release" only then (view-die design §3.3): the
   * locked pip while the same arrow would release it (not Line mid-chain,
   * where an arrow locks the segment's axis), the pinned pip of a Shift pin,
   * the custom pip of a pinned custom plane. False for a disabled pip.
   */
  pipWillRelease: (pip: PlanePip) => boolean

  /**
   * Subscribe to the drawing-plane state. Called once at subscription, then
   * whenever the plane, pip, hold, the custom pip's enablement, or any
   * pip's `pipWillRelease` changed:
   * checked after every rendered frame and after a pip click (cheap: one
   * state build and a string compare per frame). Returns the unsubscribe.
   */
  subscribeDrawPlaneState: (cb: (state: DrawPlaneState | null) => void) => () => void

  /** Test-only: what the transform tools' hover highlight covers right now
   *  (`SceneRenderer.getHoverHighlight`), or null when nothing is highlighted. */
  getHoverHighlight: () => { objects: bigint[]; instances: bigint[]; guide: bigint | null } | null

  /** Test-only: the world ray the pointer at canvas-relative CSS pixel
   *  (`x`, `y`) casts for the camera as it is now, built exactly as the
   *  pointer-move path builds it (`makeWorldRay`). */
  rayAtCanvasPoint: (x: number, y: number) => { origin: [number, number, number]; direction: [number, number, number] }

  /**
   * Count of animation-frame callbacks the on-demand render pump
   * (`renderScheduler.ts`, docs/design/v1.1-cycle.md Lane F — "Render loop
   * on demand") has actually run since mount. Test-only instrumentation:
   * `idle.spec.ts` asserts this barely advances while the viewport sits
   * idle, and advances-then-settles across an orbit drag.
   */
  frameCount: () => number

  /**
   * The camera's current pose (position, orbit target, vertical FOV) —
   * the read complement of `setCamera`, for tests that assert framing
   * (e.g. that Zoom Extents re-targeted onto a placed instance).
   */
  getCamera: () => {
    position: [number, number, number]
    target: [number, number, number]
    fovDeg: number
  }
  /**
   * The camera's full working view (projection + fov + eye/target/up),
   * for document-save persistence (docs/design/camera.md §5) — see
   * `getCameraState`'s doc comment for how this differs from `getCamera`.
   */
  getCameraState: () => {
    projection: Projection
    fovDeg: number
    /** The height the view spans at `target`, world meters (the parallel
     * frustum's height under parallel) — kernel `CameraState.parallel_height`. */
    parallelHeight: number
    eye: [number, number, number]
    target: [number, number, number]
    up: [number, number, number]
  }
  /**
   * Restores a full camera view saved by `getCameraState` — the document-
   * load complement (design §5). Handles a projection change either
   * direction.
   */
  applyCameraState: (state: {
    projection: Projection
    fovDeg: number
    /** Omitted by a caller that has none (an older saved view): the
     * height the perspective view spans at `target` stands in. */
    parallelHeight?: number
    /** A scene camera's stored frame ratio: held (fitted into the window)
     * until the user moves the camera. Omitted = a free camera. */
    aspectRatio?: number
    eye: [number, number, number]
    target: [number, number, number]
    up: [number, number, number]
  }) => void
  /**
   * Animate the camera to `state` over `durationMs` (docs/design/scenes.md
   * §5 "Tween mechanics"): eye and target lerp, the look rotation slerps
   * (a per-component up lerp rolls on large moves), fov lerps, ease-in-out.
   * A projection change happens instantly at the start. Any camera input
   * (an OrbitControls `start`) cancels the tween where it is — the user
   * wins. `durationMs <= 0` or reduced-motion applies instantly through
   * `applyCameraState`. `onDone(completed)` fires once when the tween ends
   * or is cancelled/superseded.
   */
  tweenCameraState: (
    state: {
      projection: Projection
      fovDeg: number
      parallelHeight?: number
      aspectRatio?: number
      eye: [number, number, number]
      target: [number, number, number]
      up: [number, number, number]
    },
    durationMs: number,
    onDone?: (completed: boolean) => void,
  ) => void
  /** Cancel an in-flight `tweenCameraState`, leaving the camera where it is. */
  cancelCameraTween: () => void
  /**
   * Set (or clear, with `null`) the section plane from OUTSIDE the tool —
   * document load and Scene activation (docs/design/scenes.md §4): the
   * kernel now owns the persisted plane and this viewport's SectionManager
   * mirrors it. Updates the manager, the renderer clip, and fires
   * `onSectionChanged` like every other committed change so the parent's
   * kernel/menu mirrors stay in step. Normal points at the removed side.
   */
  setSectionPlane: (plane: { origin: [number, number, number]; normal: [number, number, number]; active: boolean } | null) => void
  /**
   * Re-pose the camera at the default home view, `scale`× the meter-scale
   * distance (the welcome screen's unit choice re-frames a blank document —
   * see settings/units.ts homeFramingScale). Callers guard that the scene is
   * empty; this never inspects geometry.
   */
  setHomeFraming: (scale: number) => void
  /** Put the camera's `up` back on world +Z, keeping the eye, target and view
   * direction. For a document that arrives without a saved camera, which
   * must not inherit an inverted view from the one before it. */
  setUpright: () => void
  /**
   * Reset the camera to the default 3/4 home view and frame the whole visible
   * model (an empty scene keeps the unit-aware home distance at the origin).
   * Always lands in perspective at the default field of view.
   */
  goHomeView: () => void
  /**
   * Update the renderer's hidden object/instance sets.  Hidden groups have
   * `.visible = false` (not raypicked by three.js tools) and are excluded from
   * the kernel pick results in the Select tool path.
   *
   * `opts.fadeMs`, when given, opts into `SceneRenderer.setHiddenFaded`'s
   * opacity tween (design_handoff_shop_mode/README.md §4's isolate fade)
   * instead of the plain instant hide/reveal — omitted entirely (not even an
   * explicit `undefined` third argument) by every editor call site, so the
   * editor's own hide/reveal behavior is byte-identical to before this
   * option existed. Shop Mode is the only caller that ever passes it
   * (`ShopApp.tsx`'s `pushHidden`), and only from its isolate/show-all
   * paths — the Parts sheet's own eye toggles call this with no third
   * argument at all, same as the editor.
   */
  setHidden: (hiddenObjectIds: bigint[], hiddenInstanceIds: bigint[], opts?: { fadeMs?: number }) => void
  /** Select every visible top-level node + free sketch (Edit ▸ Select All);
   * inside a group's editing context, its direct members. */
  selectAll: () => void
  /** Edit ▸ Invert Selection: everything Select All would pick that is not
   * selected now, replacing the selection. A selected line or curve counts
   * its whole connected shape as selected, so that shape stays out. */
  invertSelection: () => void
  /** Show/hide the origin axes (View ▸ Axes). */
  setAxesVisible: (visible: boolean) => void
  /** Show/hide the part-axes overlay (View ▸ Part Axes). */
  setPartAxesVisible: (visible: boolean) => void
  /** View ▸ Realistic Materials: draw reflective materials with their
   *  reflection, or every face as with the mode off. */
  setRealisticMaterials: (on: boolean) => void
  /** The part-axes overlay as drawn now: its visibility and each triad's origin (test accessor). */
  getPartAxesInfo: () => { visible: boolean; origins: [number, number, number][] }
  /** Show/hide the ground grid (View ▸ Grid). */
  setGridVisible: (visible: boolean) => void
  /**
   * The document's view style (kernel `ViewStyle`, a `.skp`'s backdrop):
   * the clear color becomes the sky color above the horizon (else the
   * background), and the ground plane paints the ground color, or only
   * its grid lines when the style has no ground. `null` returns to Hew's
   * own theme-driven look.
   */
  setViewStyle: (style: ViewStyleColors | null) => void
  /** The backdrop as painted now (test accessor): the clear color and the
   * ground plane's fill color and whether it fills. */
  getBackdropInfo: () => { clearColor: number; groundColor: number; groundFilled: boolean }
  /** Whole-model Shaded / X-ray / Wireframe (View menu): drawing and
   * picking both follow it. Per window, never saved. */
  setRenderMode: (mode: RenderMode) => void
  getRenderMode: () => RenderMode
  /** Show/hide all construction guides (View ▸ Guides). */
  setGuidesVisible: (visible: boolean) => void
  /** Show/hide thin tangent-edge lines (View ▸ Tangent Edges). */
  setTangentEdgesVisible: (visible: boolean) => void
  /** Test hook: tangent-edge line counts and visibility. */
  getTangentEdgeInfo: () => { lines: number; visible: number; segments: number }
  /** Test hook: how the world objects are drawn (`worldBatches.ts`). */
  getWorldBatchInfo: () => { active: boolean; chunks: number; resting: number; single: number; hidden: number; strays: number }
  /** Test hook: how many Smooth objects have a cage wire, and how many show it. */
  getCageOverlayInfo?: () => { objects: number; visible: number }
  /** Delete every construction guide (Edit ▸ Delete Guide Lines). */
  deleteAllGuides: () => void
  /** Reset the movable drawing axes (tool-parity §4) to world identity
   *  (View ▸ Reset Drawing Axes) — same commit path as the Drawing Axes tool's own
   *  `set_axes`, one undo step. */
  resetAxes: () => void
  /**
   * Commit whatever the in-viewport annotation editor currently has pending
   * (`AnnotationEditor`'s Enter/blur) — either an edit to an existing
   * annotation's text (a dimension's `text_override`, or a leader's
   * content) or a brand-new leader text placed by the Text tool. No-op if
   * nothing is pending (e.g. a stray call after the editor already closed).
   */
  commitAnnotationEditorText: (text: string) => void
  /** Discard whatever the in-viewport annotation editor currently has
   * pending (Esc) — no kernel call, unlike `commitAnnotationEditorText`. */
  cancelAnnotationEditor: () => void
  /**
   * Test/E2E: the currently rendered label text for annotation `id` (the
   * app-computed measurement, or its `text_override`), or `null` if not
   * live/rendered — proves a unit-setting change actually re-labels a
   * dimension without reading the rasterized canvas texture directly.
   */
  getAnnotationLabel: (id: bigint) => string | null
  /**
   * Test/E2E: the material each rendered placement of instance `id`
   * inherits (the renderer's own record, `u64::MAX` for none), or `null`
   * when the instance is not rendered — proves a placement repaints
   * without reading pixels.
   */
  getInstanceRenderedInherited: (id: bigint) => bigint[] | null
  /**
   * Test/E2E: the current world-space position of annotation `id`'s text
   * billboard (the same point the double-click-to-edit gesture projects to
   * place the in-viewport editor), or `null` if `id` isn't live/rendered.
   * Lets a pixel-precision E2E check that a dimension's LABEL actually
   * rendered sample the real render-time anchor — correct for both a linear
   * dimension's 'broken' (label centered on the line) and 'outside' (label
   * pushed past an end) gap-layout modes — rather than guessing at the
   * line's midpoint.
   */
  getAnnotationTextWorldPosition: (id: bigint) => [number, number, number] | null
  /**
   * Toggle the placed section plane's active (clipping) flag — "Toggle
   * Section Plane Active" (menu + palette), SketchUp's "Active Cut". A
   * no-op when no section is placed. Session-only view state, exactly like
   * `setAxesVisible`/`setGuidesVisible` above (DESIGN §2).
   */
  toggleSectionActive: () => void
  /**
   * Test/E2E: the current session section (`{ origin, normal, active }`) or
   * null. Reads the same SectionManager the tool/menu mutate — no document
   * state. Observe-only, like `getCamera`.
   */
  getSectionState: () => { origin: [number, number, number]; normal: [number, number, number]; active: boolean } | null
  /**
   * Test/E2E: section-plane render diagnostics — whether the widget overlay
   * is built, the widget's own clip count (must be 0 — overlays never clip),
   * the clip-plane count on a specific rendered object/instance face material
   * (-1 if that node isn't rendered), and the active clip plane's world
   * normal + constant (null when inactive) so a spec can assert the clip
   * SIDE. Lets a spec assert the real-wiring clip state unit tests can't reach.
   */
  getSectionRenderInfo: (
    kind: 'object' | 'instance',
    id: bigint,
  ) => {
    widget: boolean
    widgetClipCount: number
    nodeClipCount: number
    clipPlane: { normal: [number, number, number]; constant: number } | null
  }
  /**
   * Serialize the current scene (objects + instances) to a binary glTF
   * (.glb) buffer via `crates/mesh-export` (the shared Rust writer,
   * `wasmScene.export`). Resolves null when nothing exports (an empty
   * document, or everything collapsing to degenerate triangles).
   */
  exportGlb: (cages?: boolean) => Promise<Uint8Array | null>
  /**
   * Serialize the current scene (objects + instances) to a binary STL
   * buffer via `crates/mesh-export` — millimeter scale, Z-up, cylinder
   * walls re-faceted at `segmentsPerTurn` (0 = stored facets). Resolves
   * null when nothing exports.
   */
  exportStl: (segmentsPerTurn: number, cages?: boolean) => Promise<Uint8Array | null>
  /**
   * Serialize the current scene (objects + instances) to a 3MF container
   * via `crates/mesh-export` — meter unit, Z-up, one named colored mesh
   * per part, colors via core-spec `<basematerials>`. Resolves null when
   * nothing exports.
   */
  export3mf: (cages?: boolean) => Promise<Uint8Array | null>
  /**
   * Serialize the current scene (objects + instances) to a USDZ container
   * via `crates/mesh-export` (docs/design/shop-mode.md §5) — meter unit,
   * Y-up, one `Xform`+`Mesh` prim per part with `UsdPreviewSurface`
   * materials, for AR Quick Look and USD pipelines. Resolves null when
   * nothing exports.
   */
  exportUsdz: (cages?: boolean) => Promise<Uint8Array | null>
  /**
   * Camera ▸ Parallel Projection (docs/design/camera.md §1): toggles between
   * perspective and parallel projection, visually stable at the orbit
   * target. `onProjectionChange` (a Props callback) reports the result so
   * the parent's checkbox state never needs a separate `getProjection` poll.
   */
  toggleProjection: () => void
  /** The active projection right now — for callers that need it
   * synchronously (e.g. gating a fov-dependent affordance under parallel
   * projection, which has no lens) rather than waiting on the next
   * `onProjectionChange` callback. */
  getProjection: () => Projection
  /**
   * Set the perspective vertical fov directly (degrees, clamped to
   * `[MIN_FOV_DEG, MAX_FOV_DEG]` — `cameraRig.ts`). The normal path is typing
   * into the Zoom tool's VCB (design §2); this is the equivalent direct/test
   * entry point. No-op on the orthographic frustum — fov is a
   * perspective-only property that persists across a projection toggle.
   */
  setFov: (deg: number) => void
}

/** Build a normalised world-space ray from NDC (-1..1) coords and a camera.
 * Projection-agnostic: `Vector3.unproject` works identically for a
 * perspective or orthographic camera (docs/design/camera.md §1) — picking
 * needed no change at all when Parallel Projection landed, only this type
 * widening. */
function makeWorldRay(
  ndcX: number,
  ndcY: number,
  camera: THREE.Camera,
): Ray {
  const near = new THREE.Vector3(ndcX, ndcY, -1).unproject(camera)
  const far = new THREE.Vector3(ndcX, ndcY, 1).unproject(camera)
  const dir = far.clone().sub(near).normalize()
  return {
    origin: [near.x, near.y, near.z],
    direction: [dir.x, dir.y, dir.z],
  }
}

/** Convert a DOM mouse/pointer event to NDC coordinates given the canvas element */
function pointerToNDC(
  ev: MouseEvent,
  canvas: HTMLElement,
): [number, number] {
  const rect = canvas.getBoundingClientRect()
  const x = ((ev.clientX - rect.left) / rect.width) * 2 - 1
  const y = -((ev.clientY - rect.top) / rect.height) * 2 + 1
  return [x, y]
}

/** Ground grid colors, dark/light.
 *
 * `ground` is the plane's own base tint (distinct from — and, per testing,
 * darker than — the sky/clear-color above, so there's a visible horizon
 * even between grid lines); `major`/`minor` are the line colors. Dark-mode
 * lines were brightened significantly per testing ("almost invisible in
 * dark mode... needs a lighter hue") — light mode's original values tested
 * well and are unchanged. */
const GROUND_GRID_COLORS: Record<'light' | 'dark', { ground: number; major: number; minor: number }> = {
  dark: { ground: 0x0c0e11, major: 0x8b95a3, minor: 0x565f6b },
  light: { ground: 0xd7dee6, major: 0xb0b8c2, minor: 0xd8dee5 },
}

const ORIGIN_AXIS_COLORS: Record<'light' | 'dark', { x: [number, number, number]; y: [number, number, number]; z: [number, number, number] }> = {
  // Normalized 0-1 RGB (vertex colors), not hex — matches DARK_AXIS_COLORS/
  // LIGHT_AXIS_COLORS in axisColors.ts (#e85a60/#5fce80/#5f96eb dark,
  // #d6454b/#28a055/#2d78e1 light) converted to float triples.
  dark: { x: [0.910, 0.353, 0.376], y: [0.373, 0.808, 0.502], z: [0.373, 0.588, 0.922] },
  light: { x: [0.839, 0.271, 0.294], y: [0.157, 0.627, 0.333], z: [0.176, 0.471, 0.882] },
}

/**
 * Shop Mode's read-only tool-switch allowlist (shop-mode adversarial
 * review, CRITICAL finding 1) — the only three tools `readOnly` Shop Mode
 * ever exposes chrome for (`ShopApp.tsx`'s own `ShopToolName`/
 * `TOOL_SEGMENTS`). `switchToolRef`'s switch statement below is the ONE
 * choke point every tool switch funnels through (a keyboard shortcut, a
 * palette-shaped verb, any future caller), so consulting this at its very
 * top makes every one of those callers safe by construction — no branch
 * further down needs its own `readOnly` check. Exported as a standalone
 * pure predicate (rather than inlined in the closure) so it's unit-testable
 * without mounting the whole component/WASM stack, mirroring this file's
 * existing `computeEditContext`/`applyEditContext` precedent.
 */
export function isToolSwitchAllowedUnderReadOnly(toolName: string): boolean {
  return toolName === 'Select' || toolName === 'Orbit' || toolName === 'Tape Measure'
}

/** Each axis half's nominal world length — beyond the camera's DEFAULT
 * far-clip of 100 (see `buildOriginAxes`) — before any Tape Measure rescale
 * has scaled it. Exported as a named constant (not just a literal `150` at
 * the one call site) because `Viewport.tsx`'s mount effect also needs it as
 * the SEED value for `axesHalfLength`, the running length a rescale scales
 * in lockstep with the camera's far-clip (see `applyRescaleToView`) so the
 * "always beyond far" invariant below keeps holding after the model's size
 * changes. */
export const AXIS_HALF_LENGTH_DEFAULT = 150

/** World origin axis lines, colored for `theme`, `halfLength` long (beyond
 * the camera's far-clip at whatever scale the document is currently at) to
 * always run off the edge of the visible world in every direction, reading
 * as "infinite" without needing a shader.
 *
 * Rendered as fat lines (`Line2`/`LineMaterial`) rather than `LineBasicMaterial`
 * because WebGL ignores `linewidth` on plain lines — every line is 1px, which
 * read as dim/thin regardless of the (already vibrant) axis colors (Refinement
 * pass, issue C). Each axis is two segments: a SOLID positive half and a
 * DASHED negative half (SketchUp convention — the dashing distinguishes the
 * +/- direction of each axis). `LineMaterial.resolution` must track the canvas
 * size for correct pixel width; `updateAxisResolution` handles that on build,
 * resize, and theme rebuild. Rebuilt (not mutated) on every theme change. */
const AXIS_WIDTH_POS = 2.6 // px — solid positive halves
const AXIS_WIDTH_NEG = 1.8 // px — dashed negative halves

/** Desired on-screen dash/gap length (px) for the negative axis halves'
 * dash pattern, kept SCREEN-constant rather than world-constant —
 * `LineMaterial.dashSize`/`gapSize` are world-space lengths, so a flat
 * world constant (the former 0.28/0.22 m) reads solid at cm-scale work (one
 * dash+gap period dwarfs the whole visible model) and only reads clearly
 * dashed around 10 m scale. Recomputed every rendered frame in
 * `clampOriginAxes` via `screenConstantWorldHalf`, using distance from the
 * camera to the world origin as the reference distance (the same distance
 * the near-margin calc just below already uses). Ratio kept close to the
 * original world-constant values (0.28/0.22 ≈ 56/44) — only the sizing
 * model changes, not the look. Set once here too, as a reasonable initial
 * value before the first frame's `clampOriginAxes` call overwrites it. */
const AXIS_DASH_SCREEN_PX = 9
const AXIS_GAP_SCREEN_PX = 7
// Floor so dash/gap never collapse to (near) zero world size when the
// camera sits right on top of the origin — mirrors ScaleTool's
// MIN_GRIP_WORLD_HALF pattern (viewport/math.ts's screenConstantWorldHalf).
const AXIS_DASH_MIN_WORLD = 1e-5

function buildAxisLine(
  from: [number, number, number],
  to: [number, number, number],
  color: [number, number, number],
  dashed: boolean,
): Line2 {
  const geo = new LineGeometry()
  geo.setPositions([...from, ...to])
  const mat = new LineMaterial({
    color: new THREE.Color(color[0], color[1], color[2]).getHex(),
    linewidth: dashed ? AXIS_WIDTH_NEG : AXIS_WIDTH_POS,
    dashed,
    // Placeholder pre-first-frame values — `clampOriginAxes` overwrites both
    // to a screen-constant size before the first `renderer.render()` call
    // ever runs (it's invoked synchronously at the end of mount, not only
    // from the rAF loop). Only meaningful if this material were ever read
    // before that, which never happens in practice.
    dashSize: 0.28,
    gapSize: 0.22,
    transparent: dashed,
    opacity: dashed ? 0.75 : 1,
    depthTest: true,
    // Axes are geometrically coincident with ground-sketch lines and any
    // object edge drawn along them (a box on the origin shares its vertical
    // edge with +Z); the bias — not a world-space lift — is what resolves
    // those depth ties deterministically. See depthPolicy.ts.
    polygonOffset: true,
    polygonOffsetFactor: DEPTH_BIAS.AXES,
    polygonOffsetUnits: DEPTH_BIAS.AXES,
  })
  const line = new Line2(geo, mat)
  if (dashed) line.computeLineDistances()
  line.renderOrder = 1 // draw over the grid plane
  // Metadata for the per-frame camera-plane clamp (`clampOriginAxes`): the
  // half's nominal far endpoint (`from` is always the origin) and the last
  // written clamp params so unclamped frames cost nothing.
  line.userData.axisEnd = to
  line.userData.clampT = [0, 1]
  // The clamp rewrites endpoints in place; skip the stale computed bounds
  // rather than recomputing them per frame (the axes are essentially always
  // in view anyway — they span the whole world).
  line.frustumCulled = false
  return line
}

/**
 * Clip every axis half's rendered segment to a slightly enlarged view
 * frustum, in float64 — called once per rendered frame (camera changes only
 * reach the GPU through a render).
 *
 * Why: each half is a single 150 m fat-line segment, and `LineMaterial`
 * handles extreme segments badly in two distinct ways, both measured by the
 * line-stability probes (`edge-stability.spec.ts`):
 *
 *  1. Whenever a half extends behind the camera (orbit low over the ground
 *     and -Y is behind you; look down at a model and +Z is), the vertex
 *     shader trims the segment at the near plane — and that trim is
 *     catastrophically noisy in float32: the trimmed endpoint lands at
 *     w ≈ near, where the perspective division amplifies the rounding noise
 *     of the 150 m-magnitude view-space coordinates ~100×, so the whole
 *     on-screen quad wobbles by a few tenths of a pixel per repaint. During
 *     an orbit's damping tail that reads as the axis shimmering — worst
 *     where it overlays high-contrast coincident linework (the blue +Z axis
 *     sharing a cube's vertical edge). Measured: ~600 hard pixel flips per
 *     sub-pixel repaint at a 34 m pose, all tracing trimmed halves; 0 on
 *     untrimmed ones.
 *
 *  2. Even with the near-plane case handled, an endpoint that projects far
 *     outside the viewport (tens of thousands of pixels, for a half receding
 *     toward the camera plane) makes the rasterizer interpolate depth and
 *     dash-distance across a gigantic quad of which the screen shows a tiny
 *     parameter sliver — imprecisely enough that the depth-bias ladder
 *     (depthPolicy.ts, a few depth quanta) drowns: an axis over a coincident
 *     model edge stayed nondeterministic (~200 hard flips) until the bias
 *     was cranked to hundreds of quanta, which is no longer a hairline.
 *
 * Fix for both: clip each half here, in float64, to a modestly enlarged view
 * frustum (near plane at a distance-scaled margin, side planes pushed out
 * FRUSTUM_SLACK×), every rendered frame. The shader then never trims, and
 * every endpoint it sees projects within ~1.5 screens, so its float32
 * interpolation is exact to well under one depth quantum and the ladder's
 * single-digit biases resolve ties deterministically. The clipped-away
 * portions are off-screen by construction; the dash phase stays anchored at
 * the origin because the distance attributes are rewritten to the clipped
 * parameter range.
 *
 * Also recomputes the negative (dashed) halves' `dashSize`/`gapSize` every
 * frame here, piggybacking on this function's existing per-frame call sites
 * rather than adding a new one: a screen-constant dash pattern needs the
 * same camera-distance-to-origin figure this function already derives for
 * `margin` (see `screenConstantWorldHalf`'s doc comment in `math.ts` for the
 * general technique — same one `ScaleTool.updateGripScale` uses per-grip).
 * `dashSize`/`gapSize` are plain `LineMaterial` uniforms (not a `dashed`
 * flag flip), so writing them every frame recompiles nothing.
 *
 * Projection-agnostic (docs/design/camera.md §1): under perspective the
 * side-plane bound GROWS with view-space depth (a true cone,
 * `bound(-z) = tanH·(-z)`); under parallel projection it's a CONSTANT
 * half-width/height independent of depth (a box, not a cone — apparent
 * size doesn't track distance under ortho at all). Folding both into
 * `hBoundBase + hBoundSlope·(-bz)` (ortho: `hBoundSlope = 0`, so the
 * depth-dependent term drops out entirely) lets the per-child plane math
 * below stay a single formula either way — no `instanceof PerspectiveCamera`
 * branch in the clip loop itself.
 */
const FRUSTUM_SLACK = 1.5
function clampOriginAxes(group: THREE.Group, rig: CameraRig, viewportHeightPx: number): void {
  // View transform in float64: three stores matrix elements and camera pose
  // as JS numbers, so composing the two matrix-vector products here (rather
  // than in the f32 vertex shader) is what buys the precision. Recompute the
  // inverse from the camera's current pose — `camera.matrixWorldInverse` is
  // only refreshed by `renderer.render`, i.e. it still holds LAST frame's
  // pose here, and a stale view would misclip the very frame captured right
  // after a programmatic `setCamera` jump.
  const camera = rig.active
  camera.updateMatrixWorld()
  const m = _axisView.copy(camera.matrixWorld).invert().elements
  // View-space position of the world origin (the shared start of every half).
  const ax = m[12]
  const ay = m[13]
  const az = m[14]
  // Near margin: comfortably past the near plane, growing with camera
  // distance so the float noise floor (ulps of camera/axis coordinate
  // magnitudes) stays orders of magnitude below one depth/pixel quantum at
  // every scale. `rig.perspective.near` is always current: CameraRig keeps
  // both cameras' near/far synced through every toggle.
  const margin = Math.max(4 * rig.perspective.near, 0.02 * camera.position.length())

  let hBoundBase: number, hBoundSlope: number, vBoundBase: number, vBoundSlope: number
  if (rig.projection === 'perspective') {
    const tanV = Math.tan((rig.perspective.fov * Math.PI) / 360) * FRUSTUM_SLACK
    const tanH = tanV * rig.perspective.aspect
    hBoundBase = tanH * -az
    hBoundSlope = tanH
    vBoundBase = tanV * -az
    vBoundSlope = tanV
  } else {
    const o = rig.orthographic
    hBoundBase = ((o.right - o.left) / (2 * o.zoom)) * FRUSTUM_SLACK
    vBoundBase = ((o.top - o.bottom) / (2 * o.zoom)) * FRUSTUM_SLACK
    hBoundSlope = 0
    vBoundSlope = 0
  }

  // Screen-constant dash/gap sizing for the negative halves, via the active
  // projection's worldPerPixel (docs/design/camera.md §1) — same
  // camera-distance-to-origin reference the near `margin` above uses for
  // perspective; ortho's worldPerPixel ignores the distance argument
  // entirely (distance-independent by definition).
  const { dashSize: dashWorld, gapSize: gapWorld } = axisDashGapWorldFromWorldPerPixel(
    AXIS_DASH_SCREEN_PX,
    AXIS_GAP_SCREEN_PX,
    rig.worldPerPixel(camera.position.length(), viewportHeightPx),
    AXIS_DASH_MIN_WORLD,
  )

  for (const child of group.children) {
    if (!(child instanceof Line2)) continue
    // Unconditional every frame (unlike the clip below, which skips once
    // converged) — the clamp's [t0,t1] can stay unchanged across a pure
    // dolly that never crosses a clip plane, but the dash pattern must still
    // rescale with distance.
    const mat = child.material as LineMaterial
    if (mat.dashed) {
      mat.dashSize = dashWorld
      mat.gapSize = gapWorld
    }
    const end = child.userData.axisEnd as [number, number, number]
    // View-space direction origin→end (rotation part only — `end` is a
    // position but the origin's translation cancels in the difference).
    const bx = m[0] * end[0] + m[4] * end[1] + m[8] * end[2]
    const by = m[1] * end[0] + m[5] * end[1] + m[9] * end[2]
    const bz = m[2] * end[0] + m[6] * end[1] + m[10] * end[2]

    // Clip the parameter range [t0, t1] of origin→end against five planes,
    // each linear in t (view space: camera at 0 looking down -z, so the
    // depth in front is -z):
    //   depth:  -z(t) ≥ margin
    //   sides:  |x(t)| ≤ hBound(-z(t)),  |y(t)| ≤ vBound(-z(t))
    let t0 = 0
    let t1 = 1
    // Each constraint as g(t) = c + d·t ≥ 0.
    const planes: Array<[number, number]> = [
      [-az - margin, -bz],
      [hBoundBase - ax, hBoundSlope * -bz - bx],
      [hBoundBase + ax, hBoundSlope * -bz + bx],
      [vBoundBase - ay, vBoundSlope * -bz - by],
      [vBoundBase + ay, vBoundSlope * -bz + by],
    ]
    for (const [c, d] of planes) {
      if (d === 0) {
        if (c < 0) t0 = t1 = 0 // wholly outside this plane — degenerate
      } else {
        const tc = -c / d
        if (d > 0) {
          if (tc > t0) t0 = tc
        } else if (tc < t1) {
          t1 = tc
        }
      }
    }
    if (t0 >= t1) t0 = t1 = 0 // no visible span — collapse (nothing drawn)

    const cached = child.userData.clampT as [number, number]
    if (cached[0] === t0 && cached[1] === t1) continue
    cached[0] = t0
    cached[1] = t1

    // Rewrite the single segment instance in place (instanceStart/End share
    // one interleaved buffer: [sx,sy,sz,ex,ey,ez]).
    const geo = child.geometry
    const posAttr = geo.attributes.instanceStart as THREE.InterleavedBufferAttribute
    const arr = posAttr.data.array as Float32Array
    arr[0] = end[0] * t0
    arr[1] = end[1] * t0
    arr[2] = end[2] * t0
    arr[3] = end[0] * t1
    arr[4] = end[1] * t1
    arr[5] = end[2] * t1
    posAttr.data.needsUpdate = true

    // Keep dashes world-anchored at the origin: distances are the clamped
    // parameter range scaled by the half's full length.
    const distAttr = geo.attributes.instanceDistanceStart as THREE.InterleavedBufferAttribute | undefined
    if (distAttr !== undefined) {
      const len = Math.hypot(end[0], end[1], end[2])
      const darr = distAttr.data.array as Float32Array
      darr[0] = t0 * len
      darr[1] = t1 * len
      distAttr.data.needsUpdate = true
    }
  }
}
const _axisView = new THREE.Matrix4()
const _partAxesPoint = new THREE.Vector3()

function buildOriginAxes(theme: 'light' | 'dark', halfLength: number = AXIS_HALF_LENGTH_DEFAULT): THREE.Group {
  const group = new THREE.Group()
  group.name = 'OriginAxes'

  const L = halfLength
  // Exactly at Z=0 — the axes must be geometrically coplanar with the ground
  // grid and ground sketches at every zoom (a former +0.002 world-space lift
  // read as the axes floating above a cm-scale sketch). The grid is a
  // non-depth-writing backdrop, so there is nothing to z-fight; coincident
  // lines are settled by the depth-bias ladder instead (depthPolicy.ts).
  const { x: xc, y: yc, z: zc } = ORIGIN_AXIS_COLORS[theme]

  // X (red): solid +X, dashed -X
  group.add(buildAxisLine([0, 0, 0], [L, 0, 0], xc, false))
  group.add(buildAxisLine([0, 0, 0], [-L, 0, 0], xc, true))
  // Y (green): solid +Y, dashed -Y
  group.add(buildAxisLine([0, 0, 0], [0, L, 0], yc, false))
  group.add(buildAxisLine([0, 0, 0], [0, -L, 0], yc, true))
  // Z (blue): solid +Z, dashed -Z (below ground)
  group.add(buildAxisLine([0, 0, 0], [0, 0, L], zc, false))
  group.add(buildAxisLine([0, 0, 0], [0, 0, -L], zc, true))

  return group
}

// Scratch objects for `updateOriginAxesFrame`, reused across calls (every
// render frame) to avoid an allocation per frame — same pattern as
// `_axisView` above.
const _axesBasis = new THREE.Matrix4()
const _axesQuat = new THREE.Quaternion()

/**
 * Orient the `OriginAxes` group to the document's current movable drawing
 * axes (tool-parity §4): the group's position becomes the frame's origin
 * and its rotation the basis spanned by the frame's red/green/blue
 * directions, so the gizmo built by `buildOriginAxes` (always in LOCAL
 * space, at the local origin along local X/Y/Z) renders at wherever the
 * frame currently is — while `buildOriginAxes`'s own per-segment coloring
 * (X=red/Y=green/Z=blue, tied to axis INDEX) and `clampOriginAxes`'s
 * frustum-clip math stay untouched, exactly as before a frame move.
 *
 * Cheap (a `Scene::axes()` call plus one quaternion-from-basis conversion)
 * so this runs unconditionally every frame — no cache/dirty-check needed.
 * At world identity this sets position (0,0,0) and an identity quaternion,
 * so an untouched document's gizmo renders pixel-identical to before this
 * existed.
 */
function updateOriginAxesFrame(group: THREE.Group, wasmScene: WasmScene): void {
  const frame = getDrawingAxes(wasmScene)
  _axesBasis.makeBasis(
    new THREE.Vector3(...frame.x),
    new THREE.Vector3(...frame.y),
    new THREE.Vector3(...frame.z),
  )
  _axesQuat.setFromRotationMatrix(_axesBasis)
  group.position.set(frame.origin[0], frame.origin[1], frame.origin[2])
  group.quaternion.copy(_axesQuat)
}

/** Point every axis `LineMaterial` at the current canvas pixel size — required
 * for `Line2` to compute correct screen-space widths. */
function updateAxisResolution(group: THREE.Group, width: number, height: number): void {
  group.traverse((child) => {
    if (child instanceof Line2) {
      ;(child.material as LineMaterial).resolution.set(width, height)
    }
  })
}

/**
 * True when the keyboard belongs to a text field or a dialog rather than to
 * the viewport: the key landed on an input, textarea, or contenteditable
 * element, or a `role="dialog"` is open (so a key that arrives on the page
 * body while a dialog is up still stays out of the drawing tools). A dialog
 * owns the keyboard unless it says `aria-modal="false"`, which the
 * non-blocking floating windows set on purpose. The viewport's typed-measurement capture and its
 * bare-key shortcuts must not run then, or the digits of a name typed in
 * Save to Library would retype the last rectangle.
 */
export function keyboardBelongsToFieldOrDialog(target: EventTarget | null): boolean {
  const el = target as HTMLElement | null
  if (el !== null && (el.tagName === 'INPUT' || el.tagName === 'TEXTAREA' || el.isContentEditable === true)) {
    return true
  }
  return modalDialogIsOpen()
}

/** Whether a modal dialog is open. A dialog's own window keydown listener
 *  (the Print Layout's Escape, for one) only hears a key the viewport has
 *  not already spent: the viewport's Escape branches that pop a context or
 *  close a session re-render and re-subscribe that listener mid-dispatch,
 *  so they yield to an open dialog. */
export function modalDialogIsOpen(): boolean {
  return document.querySelector('[role="dialog"]:not([aria-modal="false"])') !== null
}

/** The viewport's isolation: the targets asked for, how they resolved, and
 *  what existed when isolation began. */
export interface IsolationState {
  targets: IsolationTarget[]
  view: IsolationView
  baseline: IsolationBaseline
}

/** What the isolation controller reaches in the viewport around it. */
export interface IsolationControllerDeps {
  scene: IsolationScene
  /** The user's own hidden leaves (the Outliner eye and hidden tags). */
  baseHidden: () => { objects: bigint[]; instances: bigint[] }
  /** Pushes the hidden and faded sets to the renderer. */
  applyHidden: () => void
  /** Frames the isolated targets. */
  frame: (targets: IsolationTarget[]) => void
  /** How many objects are shown, or null when isolation ended. */
  onCountChange: (shown: number | null) => void
  /** The isolated targets, or null when isolation ended: called at every
   *  change of the state, so a mirror of it is never stale. */
  onTargetsChange: (targets: IsolationTarget[] | null) => void
}

/**
 * The viewport's view-only isolation (docs/design/import-health.md,
 * "Isolation") as a small state machine: the one place its state changes,
 * so every change reports the targets (`onTargetsChange`).
 */
export function createIsolationController(deps: IsolationControllerDeps): {
  state: () => IsolationState | null
  isolate: (targets: IsolationTarget[], opts?: { frame?: boolean }) => number
  clear: () => void
  refresh: () => boolean
  rebase: () => void
} {
  let state: IsolationState | null = null
  const assign = (next: IsolationState | null): void => {
    state = next
    deps.onTargetsChange(next === null ? null : [...next.targets])
  }

  function clear(): void {
    if (state === null) return
    assign(null)
    deps.applyHidden()
    deps.onCountChange(null)
  }

  /** Isolates `targets`, replacing any isolation on; 0 (and none) when no
   *  target exists. */
  function isolate(targets: IsolationTarget[], opts?: { frame?: boolean }): number {
    const baseline = isolationBaseline(deps.scene)
    const view = resolveIsolation(deps.scene, targets, baseline, deps.baseHidden())
    if (view === null) {
      clear()
      return 0
    }
    assign({ targets: view.targets, view, baseline })
    deps.applyHidden()
    deps.onCountChange(view.count)
    if (opts?.frame !== false) deps.frame(view.targets)
    return view.count
  }

  /** Re-resolves against the live document; true when what draws or hides
   *  changed. */
  function refresh(): boolean {
    if (state === null) return false
    const view = resolveIsolation(deps.scene, state.targets, state.baseline, deps.baseHidden())
    if (view === null) {
      clear()
      return true
    }
    if (sameView(view, state.view)) return false
    const countChanged = !sameTargets(view.targets, state.targets) || view.count !== state.view.count
    assign({ targets: view.targets, view, baseline: state.baseline })
    // Objects made while isolated are not in the baseline: they stay shown.
    deps.applyHidden()
    if (countChanged) deps.onCountChange(view.count)
    return true
  }

  /** The user's own hidden leaves changed (they are never drawn as faded
   *  context): re-resolves without pushing to the renderer, which the
   *  caller does next. */
  function rebase(): void {
    if (state === null) return
    const view = resolveIsolation(deps.scene, state.targets, state.baseline, deps.baseHidden())
    if (view === null) {
      assign(null)
      deps.onCountChange(null)
    } else {
      assign({ targets: view.targets, view, baseline: state.baseline })
    }
  }

  return { state: () => state, isolate, clear, refresh, rebase }
}

/**
 * The single editing-context channel (component-edit-parity.md phase A1):
 * reduce the app's `activeContext: NodeRef[]` breadcrumb path to the one
 * `EditContext` value every tool consults uniformly, replacing the four
 * ad-hoc duck-typed channels (`setActiveContext`/`setComponentContext`/
 * `setContextScoped`/`setActiveGroup`) that used to each derive their own
 * slice of the same path independently. An instance context resolves its
 * definition (`instance_def`) here once, so tools never have to.
 *
 * A stale/hidden deepest instance (definition lookup misses) degrades to
 * `'top'` rather than throwing — the same defensive posture
 * `activeLitSet`'s memo already takes for the identical lookup.
 */
export function computeEditContext(wasmScene: WasmScene, activeContext: NodeRef[]): EditContext {
  if (activeContext.length === 0) return { kind: 'top' }
  const deepest = activeContext[activeContext.length - 1]
  if (deepest.kind === 'object') return { kind: 'object', id: deepest.id }
  if (deepest.kind === 'group') return { kind: 'group', id: deepest.id }
  if (deepest.kind === 'instance') {
    const component = wasmScene.instance_def(deepest.id)
    if (component === undefined) return { kind: 'top' }
    return { kind: 'instance', id: deepest.id, component }
  }
  return { kind: 'top' }
}

/** Push `ctx` to `tool` if it implements the optional `setEditContext` hook
 *  (component-edit-parity.md phase A1) — a no-op for tools that don't need
 *  editing-context awareness at all. */
export function applyEditContext(tool: Tool, ctx: EditContext): void {
  if ('setEditContext' in tool) {
    ;(tool as { setEditContext(ctx: EditContext): void }).setEditContext(ctx)
  }
}

/**
 * Outcome of exploding ONE component-instance boolean operand into plain
 * world geometry — the auto-explode helper `runBooleanCore` calls per
 * instance operand (playtest finding 4: the engrave/emboss use case needs
 * booleans against 3D text, which is always a component instance, and the
 * kernel rightly refuses an instance operand outright —
 * `BooleanOperandHasInstance`, since a boolean consumes its operand and an
 * instance's geometry is shared).
 *
 * No new kernel surface: `make_unique` (give the instance its own
 * definition — the kernel error's own suggested fallback), then
 * `explode_instance` (bake its pose into plain world solids), then — for a
 * definition with more than one disjoint solid (exactly the 3D Text case,
 * one Object per extruded glyph region) — `group_nodes` folds the pieces
 * into one group so the boolean still sees a single operand (mirroring the
 * existing multi-solid boolean flow: `canBoolean` in treeModel.ts accepts
 * any number of top-level operands, and the group keeps each instance a
 * single operand).
 *
 * Each of these is its own committed undo step (no sanctioned
 * single-compound mechanism covers this sequence — `DocAction::Compound` is
 * scoped to `place_text` alone), so `steps` on EVERY outcome — success or
 * failure — reports exactly how many landed. Delta-review finding 1: a
 * non-uniformly scaled instance whose definition holds a live def-owned
 * sketch passes `make_unique` and only then fails `explode_instance`
 * (`CannotExplodeNonUniformScale`) — and `group_nodes` can likewise fail after
 * `explode_instance` already committed. Both leave `steps > 0` with the
 * operand never replaced; a caller that reads a bare failure as "nothing
 * happened" loses track of a real, undoable document mutation.
 */
export interface ExplodeInstanceSuccess {
  ok: true
  /** The plain object (single solid) or group (multiple) now standing in for the instance. */
  node: NodeRef
  /** Undo steps committed to reach this: 2 (make_unique + explode) or 3 (+ group). */
  steps: number
}

export interface ExplodeInstanceFailure {
  ok: false
  /** Undo steps already committed before the failure. 0 means the document
   *  is untouched — `make_unique` itself refused. */
  steps: number
  /** Whatever now exists in the document in the instance's place, for
   *  selection/recovery: the still-present (now-uniquely-defined) instance
   *  if only `make_unique` landed, the ungrouped exploded objects if
   *  `group_nodes` refused, or empty when nothing committed. */
  pieces: NodeRef[]
  code?: string
  message: string
}

export type ExplodeInstanceOutcome = ExplodeInstanceSuccess | ExplodeInstanceFailure

export function explodeInstanceOperand(wasmScene: WasmScene, instance: NodeRef): ExplodeInstanceOutcome {
  try {
    wasmScene.make_unique(instance.id)
  } catch (err) {
    const code = parseKernelErrorCode(err)
    const rawMsg = err instanceof Error ? err.message : String(err)
    return {
      ok: false,
      steps: 0,
      pieces: [],
      code: code ?? undefined,
      message: kernelErrorMessage(code ?? 'Unknown', rawMsg),
    }
  }

  let created: bigint[]
  try {
    created = Array.from(wasmScene.explode_instance(instance.id))
  } catch (err) {
    const code = parseKernelErrorCode(err)
    const rawMsg = err instanceof Error ? err.message : String(err)
    // make_unique committed — the instance (same handle, now on a private
    // definition) is still what's rendered in its place.
    return {
      ok: false,
      steps: 1,
      pieces: [instance],
      code: code ?? undefined,
      message: kernelErrorMessage(code ?? 'Unknown', rawMsg),
    }
  }

  if (created.length === 0) {
    return {
      ok: false,
      steps: 2,
      pieces: [],
      message: kernelErrorMessage('Unknown', 'exploding the component produced no solids'),
    }
  }

  const pieces = created.map((id): NodeRef => ({ kind: 'object', id }))
  if (created.length === 1) {
    return { ok: true, node: pieces[0], steps: 2 }
  }

  const sel = structuralSelection(pieces)
  if (sel === null) {
    // Defensive: every piece here is a freshly-created plain object, always
    // a valid kernel node id, so this should be unreachable — but the
    // exploded pieces are still real, ungrouped document state if it fires.
    return {
      ok: false,
      steps: 2,
      pieces,
      message: kernelErrorMessage('Unknown', 'could not fold the exploded pieces into a group'),
    }
  }
  try {
    const groupId = wasmScene.group_nodes(sel.kinds, sel.ids)
    return { ok: true, node: { kind: 'group', id: groupId }, steps: 3 }
  } catch (err) {
    const code = parseKernelErrorCode(err)
    const rawMsg = err instanceof Error ? err.message : String(err)
    return {
      ok: false,
      steps: 2,
      pieces,
      code: code ?? undefined,
      message: kernelErrorMessage(code ?? 'Unknown', rawMsg),
    }
  }
}

/** The live document's answers `highlightSetsFor` needs. */
function highlightDeps(wasmScene: WasmScene): HighlightDeps {
  return {
    groupMembers: (groupId) => wasmScene.group_members(groupId).map(nodeRefFromJs),
    draftGeometry: (node) => geometryOf(wasmScene, node),
  }
}

/** The component placement being edited in place, if the deepest open
 * context is one: its members highlight inside it, and sketches inside it
 * are drawn through its pose. */
function activeInstanceOf(activeContext: readonly NodeRef[]): bigint | null {
  const deepest = activeContext.length > 0 ? activeContext[activeContext.length - 1] : null
  return deepest?.kind === 'instance' ? deepest.id : null
}

/**
 * Flattens a session's direct-member list (any node kind — a group frame's
 * members can be objects, nested groups, or instances; a component frame's
 * are always plain objects) into the leaf object/instance ids the renderer's
 * isolation fade and marquee/Select-All actually need, recursing into any
 * nested member group via `getGroupMembers` (`collectLeafIds`).
 *
 * `directMembers` itself must come from the kernel's own `session_members()`
 * (`Scene.session_members` — adversarial-review finding 2, group-session.md):
 * an earlier version derived a GROUP frame's scope app-side from a
 * `top_level_nodes()` snapshot taken right before `open_group_session`,
 * diffed against the live `top_level_nodes()` on every refresh. That
 * baseline was captured once, per group id, and never invalidated — so
 * undoing back into an EARLIER bracket of the same group's session (the
 * group closes and reopens, or history rewinds across the open boundary)
 * left the stale baseline in place, misattributing unrelated top-level
 * nodes that happened to appear after the ORIGINAL open into the reopened
 * session's scope. `session_members()` has no such staleness: it is
 * re-derived from the CURRENT document on every call, correct across any
 * undo/redo re-entry into any session bracket, for either frame kind (the
 * kernel dispatches by frame type internally — see `Document::session_direct_members`).
 */
export function flattenSessionScope(
  wasmScene: WasmScene,
  directMembers: NodeRef[],
): { objectIds: Set<bigint>; instanceIds: Set<bigint> } {
  const getGroupMembers = (gid: bigint): NodeRef[] =>
    Array.from(wasmScene.group_members(gid) ?? []).map(nodeRefFromJs)
  const objectIds = new Set<bigint>()
  const instanceIds = new Set<bigint>()
  for (const m of directMembers) {
    const { objectIds: os, instanceIds: is_ } = collectLeafIds(m, getGroupMembers)
    for (const id of os) objectIds.add(id)
    for (const id of is_) instanceIds.add(id)
  }
  return { objectIds, instanceIds }
}

/**
 * Pure decision core for `ViewportApi.runBoolean`: every wasm call already
 * made, every committed undo step already counted, so the UI shell (the
 * `runBoolean` closure inside the `Viewport` component) only has to turn
 * this into scene refresh / selection / toast side effects. Split out so
 * the accounting itself — exactly what delta-review finding 1 found
 * wrong — is exercised directly against a real compiled `Scene` in tests
 * without mounting the (WebGL-backed) `Viewport` component; see
 * `pickResolution.test.ts` for the same pattern with
 * `buildAncestorChain`/`resolvePickToSelectable`.
 */
export type BooleanCoreOutcome =
  | { kind: 'ok'; node: NodeRef; autoExploded: boolean }
  | {
      kind: 'refused'
      code?: string
      message: string
      /** True when an instance operand's auto-explode was committed and
       *  then undone because the retried boolean refused: the document is
       *  back where it started, but the scene passed through other states
       *  on the way, so the caller refreshes what it renders. */
      rolledBack?: boolean
    }
  | {
      kind: 'mutated-failed'
      /** Every node now sitting in the document in place of a pre-explode
       *  instance operand — for `onSelectMany`. */
      settledNodes: NodeRef[]
      /** Total undo steps committed across all operands' auto-explode
       *  before the failure — exactly how many undos restore the original
       *  document (delta-review finding 2). */
      committedSteps: number
      /** True when every operand fully resolved and it was the RETRIED
       *  boolean itself that then failed; false when an operand's own
       *  auto-explode (make_unique/explode_instance/group_nodes) failed
       *  partway — drives which toast lead-in is accurate. */
      retryFailed: boolean
      /** Only meaningful when `retryFailed` is false: whether an EARLIER
       *  operand had already been fully exploded before this one failed —
       *  the worst case (both operands were instances, one fully exploded,
       *  the other then failed), so the toast can honestly say one
       *  committed and is left sitting exploded while the other refused. */
      otherOperandExploded: boolean
      code?: string
      message: string
    }

/** The note after a Union of plain objects that left separate pieces: they
 *  only touched or did not meet, so the kernel grouped them instead. */
export function unionPiecesNote(operands: number): string {
  return operands === 2
    ? t`They don't overlap, so Union kept them as 2 separate pieces in a group. Undo, move one a little into the other, and Union again.`
    : t`They don't all overlap, so Union kept the separate pieces in a group. Undo, move them a little into each other, and Union again.`
}

export function runBooleanCore(
  wasmScene: WasmScene,
  op: number,
  nodes: NodeRef[],
): BooleanCoreOutcome {
  // Operands are plain solids, whole groups, or (transparently exploded
  // below) component instances; the kernel composes group operands and owns
  // every eligibility rule (boolean_nodes, the group-ops design). kind:
  // 0=object, 1=group, 2=instance. Exactly two operands use the original
  // two-operand call (recorded replay fixtures and older tests depend on
  // it); any other count goes through the N-way `boolean_nodes_many`.
  const kindNum = (n: NodeRef) => (n.kind === 'group' ? 1 : n.kind === 'instance' ? 2 : 0)
  const attempt = (ops: NodeRef[]): NodeRef =>
    ops.length === 2
      ? nodeRefFromJs(wasmScene.boolean_nodes(op, kindNum(ops[0]), ops[0].id, kindNum(ops[1]), ops[1].id))
      : nodeRefFromJs(
          wasmScene.boolean_nodes_many(
            op,
            Uint8Array.from(ops.map(kindNum)),
            BigUint64Array.from(ops.map((n) => n.id)),
          ),
        )

  const operands = [...nodes]
  try {
    const node = attempt(operands)
    return { kind: 'ok', node, autoExploded: false }
  } catch (err) {
    const code = parseKernelErrorCode(err)
    if (code !== 'BooleanOperandHasInstance') {
      const rawMsg = err instanceof Error ? err.message : String(err)
      return { kind: 'refused', code: code ?? undefined, message: kernelErrorMessage(code ?? 'Unknown', rawMsg) }
    }

    // Scoped to operands that ARE instances, not one nested inside a
    // group operand's subtree (the other way this refusal can fire) —
    // finding 4's auto-explode targets the direct engrave/emboss case.
    // `committedSteps` tracks "anything committed yet" across ALL
    // operands (delta-review finding 1c: an earlier operand can fully
    // explode — up to 3 committed steps — before a later one's own
    // explode then fails; that is still a real, partial mutation, never a
    // bare no-op).
    const settledNodes: NodeRef[] = []
    let committedSteps = 0
    let anyExploded = false

    for (let i = 0; i < operands.length; i++) {
      if (operands[i].kind !== 'instance') continue
      const outcome = explodeInstanceOperand(wasmScene, operands[i])
      committedSteps += outcome.steps
      if (!outcome.ok) {
        settledNodes.push(...outcome.pieces)
        if (committedSteps === 0) {
          return { kind: 'refused', code: outcome.code, message: outcome.message }
        }
        return {
          kind: 'mutated-failed',
          settledNodes,
          committedSteps,
          retryFailed: false,
          otherOperandExploded: anyExploded,
          code: outcome.code,
          message: outcome.message,
        }
      }
      operands[i] = outcome.node
      settledNodes.push(outcome.node)
      anyExploded = true
    }

    if (committedSteps === 0) {
      // No operand was a direct instance — the refusal fired for a
      // reason this auto-explode doesn't cover (e.g. an instance nested
      // inside a group operand's subtree). Nothing committed, clean refusal.
      const rawMsg = err instanceof Error ? err.message : String(err)
      return { kind: 'refused', code, message: kernelErrorMessage(code, rawMsg) }
    }

    try {
      const node = attempt(operands)
      return { kind: 'ok', node, autoExploded: true }
    } catch (err2) {
      // The explode(s) were committed only so this boolean could run. When
      // the boolean itself refuses — a cutter that removes nothing, a
      // degenerate contact — the person asked for a boolean and got none, so
      // the document must read as untouched: roll the explode steps back
      // (each was one undo step) and report a plain refusal. Only if an
      // undo itself fails is the partial state disclosed as mutated-failed,
      // with the exact step count that restores it.
      const code2 = parseKernelErrorCode(err2)
      const rawMsg2 = err2 instanceof Error ? err2.message : String(err2)
      let rolledBack = 0
      try {
        // Each explode step was one undo entry; the returned change report
        // is a wasm handle, freed since the caller re-pulls the whole scene.
        for (; rolledBack < committedSteps; rolledBack++) wasmScene.scene_undo().free()
      } catch {
        // fall through to the honest partial-state report below
      }
      if (rolledBack === committedSteps) {
        return {
          kind: 'refused',
          code: code2 ?? undefined,
          message: kernelErrorMessage(code2 ?? 'Unknown', rawMsg2),
          rolledBack: true,
        }
      }
      return {
        kind: 'mutated-failed',
        settledNodes,
        committedSteps: committedSteps - rolledBack,
        retryFailed: true,
        otherOperandExploded: false,
        code: code2 ?? undefined,
        message: kernelErrorMessage(code2 ?? 'Unknown', rawMsg2),
      }
    }
  }
}

/**
 * May a tool act through the linked copy a pick landed on, with no context
 * to enter? Only at the top level with nothing open for editing, and only
 * when the copy is itself what a click there would select: a copy buried in
 * a closed group keeps the double-click-to-enter rule, exactly like a plain
 * object does.
 */
export function linkedPlacementPickEligible(
  wasmScene: WasmScene,
  activeContext: NodeRef[],
  sessionOpen: boolean,
  objectId: bigint,
  instanceId: bigint | undefined,
): boolean {
  if (instanceId === undefined || activeContext.length > 0 || sessionOpen) return false
  if (!wasmScene.is_linked(instanceId)) return false
  const resolved = resolvePickToSelectable(wasmScene, objectId, activeContext, instanceId)
  return resolved !== null && resolved.kind === 'instance' && resolved.id === instanceId
}

/**
 * Union or Intersect (or a Subtract whose cutter is a placement) where an
 * operand is a placement: each placement operand is made unique and exploded
 * into plain solids, then the world boolean runs. The whole thing is ONE undo
 * step labeled "… (unlinked)", and a refusal anywhere puts the document back
 * exactly (the bracket aborts), so nothing is left half-split.
 *
 * `unlinked` is how many operands were placements of a linked set, for the
 * "Unlinked N copies to join them" announcement.
 */
export type UnlinkAndJoinOutcome =
  | { kind: 'ok'; node: NodeRef; unlinked: number; exploded: number }
  | { kind: 'refused'; code?: string; message: string }

/**
 * What a placement paint refreshes: the redrawn world placements, plus the
 * linked set a painted copy belongs to, whose shared solid may have handed
 * its base to the copies (the Paint tool's `OnInstancePaintCommit`).
 */
export function instancePaintRefresh(instanceIds: bigint[], componentIds: bigint[]): RefreshTouched {
  return { instanceIds, componentIds }
}

export function booleanUnlinkingPlacements(
  wasmScene: WasmScene,
  op: number,
  a: NodeRef,
  b: NodeRef,
  ...more: NodeRef[]
): UnlinkAndJoinOutcome {
  const kindNum = (n: NodeRef) => (n.kind === 'group' ? 1 : n.kind === 'instance' ? 2 : 0)
  const operands = [a, b, ...more]
  const placements = operands.filter((n) => n.kind === 'instance')
  // Only a copy of a set of two or more counts as unlinked: a wrapper left
  // with one copy reads as a plain Object, so joining it unlinks nothing.
  const unlinked = placements.filter((n) => isLinkedSet(wasmScene, n.id)).length
  // The sets these copies leave. Settling a copy forks it out of its set
  // (Make Unique), which can leave one sibling alone there; a copy alone in
  // its set is made plain in the same step, as Delete and Explode do.
  const setsLeft = new Set<bigint>()
  for (const n of placements) {
    const def = isLinkedSet(wasmScene, n.id) ? wasmScene.instance_def(n.id) : undefined
    if (def !== undefined) setsLeft.add(def)
  }
  try {
    const node = inHistoryBracket(wasmScene, unlinked > 0 ? unlinkedLabel(opLabel(op)) : opLabel(op), () => {
      const settle = (operand: NodeRef): NodeRef => {
        if (operand.kind !== 'instance') return operand
        const outcome = explodeInstanceOperand(wasmScene, operand)
        if (!outcome.ok) {
          // Thrown so the bracket aborts and the document is restored.
          throw Object.assign(new Error(outcome.message), { code: outcome.code, plain: true })
        }
        return outcome.node
      }
      const settled = operands.map(settle)
      // Exactly two operands use the original two-operand call; any other
      // count goes through the N-way `boolean_nodes_many` (as runBooleanCore).
      const result = nodeRefFromJs(
        settled.length === 2
          ? wasmScene.boolean_nodes(op, kindNum(settled[0]), settled[0].id, kindNum(settled[1]), settled[1].id)
          : wasmScene.boolean_nodes_many(op, Uint8Array.from(settled.map(kindNum)), BigUint64Array.from(settled.map((n) => n.id))),
      )
      for (const def of setsLeft) {
        const left = Array.from(wasmScene.instances_of(def))
        if (left.length !== 1 || wasmScene.owner_definition(2, left[0]) !== undefined) continue
        try {
          wasmScene.unlink_copies(BigUint64Array.of(left[0]))
        } catch {
          // The kernel will not make this one plain here (a frozen group, a
          // stretched copy with a drawing). It stays a set of one, which
          // reads as a plain Object anyway, and the join stands.
        }
      }
      return result
    })
    return { kind: 'ok', node, unlinked, exploded: placements.length }
  } catch (err) {
    if (err instanceof Error && (err as Error & { plain?: boolean }).plain === true) {
      return { kind: 'refused', code: (err as Error & { code?: string }).code, message: err.message }
    }
    const code = parseKernelErrorCode(err)
    const rawMsg = err instanceof Error ? err.message : String(err)
    return { kind: 'refused', code: code ?? undefined, message: kernelErrorMessage(code ?? 'Unknown', rawMsg) }
  }
}

/**
 * Map a `scene_undo`/`scene_redo` catch-site error to toast copy, or null
 * when it shouldn't be toasted at all. A refused undo/redo (RestoreConflicts,
 * InverseDiverged, InverseFailed — kernelErrors.ts) used to only
 * `console.warn`, so the copy written for exactly this never reached the
 * user. A code-less error stays null: that's the "recursive use of an
 * object" trap of a poisoned instance, which the crash screen takes over
 * from, not something a toast should try to explain. Pure and exported so
 * `runUndo`/`runRedo` (closures inside Viewport's mount effect, not
 * independently callable) can be tested without mounting the component.
 */
export function mapUndoRedoError(err: unknown): { code: string; message: string } | null {
  const code = parseKernelErrorCode(err)
  if (code === null) return null
  const rawMsg = err instanceof Error ? err.message : String(err)
  return { code, message: kernelErrorMessage(code, rawMsg) }
}

/** The tools that only move the camera: those whose command stays live while
 *  a plugin command holds the document (busy/commandClass.ts). */
const CAMERA_TOOL_NAMES: ReadonlySet<string> = new Set(
  TOOL_ACTIONS.filter((a) => busyClass(a.id) === 'live').map((a) => a.tool),
)

/** `KeyboardEvent.key` values of keys that only modify another key. */
// oxlint-disable-next-line lingui/no-unlocalized-strings -- KeyboardEvent.key identifiers
const BARE_MODIFIER_KEYS: ReadonlySet<string> = new Set(['Shift', 'Control', 'Alt', 'Meta', 'AltGraph', 'CapsLock', 'Fn', 'NumLock'])

export default function Viewport({
  onBusy,
  wasmScene,
  background = 'editor-default',
  readOnly = false,
  showGrid = true,
  showAxes = true,
  onStatusChange,
  onInferenceChange,
  onSceneChange,
  onToast,
  onToolHint,
  onPrecisionChange,
  activeTool: activeToolProp,
  activeToolSeq: activeToolSeqProp,
  onInternalToolChange,
  activeContext = [],
  selectedIds = [],
  activeLitSet = null,
  onSelect,
  onSelectSnap,
  onIsolateRequest,
  onSelectMany,
  onSelectGuide,
  selectedGuides = NO_IDS,
  onSelectAnnotation,
  selectedAnnotations = NO_IDS,
  onOpenAnnotationEditor,
  onCloseAnnotationEditor,
  onEnterContext,
  onExitContext,
  onIsolationChange,
  hideRestOfModel = false,
  onHiddenRestChange,
  onIsolationTargetsChange,
  onExitAllContexts,
  onSessionChange,
  onDocumentChanged,
  onSectionChanged,
  onCameraSettled,
  onHistoryChanged,
  apiRef,
  onMeasurement,
  onRescaleArmed,
  onRescaleDismissed,
  onGuidePlaced,
  onCameraDragChange,
  onHoverSketchRegionChange,
  currentMaterialId = MATERIAL_SENTINEL,
  onProjectionChange,
  onToolReverted,
  onSampleMaterial,
  onLinkedPaint,
  onSharedShapeEdit,
  onFlyChange,
  onTapeMeasurePoints,
}: Props) {
  const containerRef = useRef<HTMLDivElement>(null)

  // Keep stable refs to latest callbacks
  const onStatusChangeRef = useRef(onStatusChange)
  onStatusChangeRef.current = onStatusChange
  const onInferenceChangeRef = useRef(onInferenceChange)
  onInferenceChangeRef.current = onInferenceChange
  const onSceneChangeRef = useRef(onSceneChange)
  onSceneChangeRef.current = onSceneChange
  const onToastRef = useRef(onToast)
  onToastRef.current = onToast
  const onBusyRef = useRef(onBusy)
  onBusyRef.current = onBusy
  const onToolHintRef = useRef(onToolHint)
  onToolHintRef.current = onToolHint
  /** Re-poll the active tool's status hint (set by the scene effect). */
  const reportToolHintRef = useRef<(() => void) | null>(null)
  const onPrecisionChangeRef = useRef(onPrecisionChange)
  onPrecisionChangeRef.current = onPrecisionChange
  const onSelectRef = useRef(onSelect)
  onSelectRef.current = onSelect
  const onSelectSnapRef = useRef(onSelectSnap)
  onSelectSnapRef.current = onSelectSnap
  const onIsolateRequestRef = useRef(onIsolateRequest)
  onIsolateRequestRef.current = onIsolateRequest
  const onSelectManyRef = useRef(onSelectMany)
  onSelectManyRef.current = onSelectMany
  const onSelectGuideRef = useRef(onSelectGuide)
  onSelectGuideRef.current = onSelectGuide
  const onSelectAnnotationRef = useRef(onSelectAnnotation)
  onSelectAnnotationRef.current = onSelectAnnotation
  const onOpenAnnotationEditorRef = useRef(onOpenAnnotationEditor)
  onOpenAnnotationEditorRef.current = onOpenAnnotationEditor
  const onCloseAnnotationEditorRef = useRef(onCloseAnnotationEditor)
  onCloseAnnotationEditorRef.current = onCloseAnnotationEditor
  const onEnterContextRef = useRef(onEnterContext)
  onEnterContextRef.current = onEnterContext
  const onExitContextRef = useRef(onExitContext)
  onExitContextRef.current = onExitContext
  const onIsolationChangeRef = useRef(onIsolationChange)
  onIsolationChangeRef.current = onIsolationChange
  const hideRestRef = useRef(hideRestOfModel)
  const onHiddenRestChangeRef = useRef(onHiddenRestChange)
  onHiddenRestChangeRef.current = onHiddenRestChange
  const updateHideRestRef = useRef<(() => void) | null>(null)
  const onIsolationTargetsChangeRef = useRef(onIsolationTargetsChange)
  onIsolationTargetsChangeRef.current = onIsolationTargetsChange
  const onExitAllContextsRef = useRef(onExitAllContexts)
  onExitAllContextsRef.current = onExitAllContexts
  const onSessionChangeRef = useRef(onSessionChange)
  onSessionChangeRef.current = onSessionChange
  const onDocumentChangedRef = useRef(onDocumentChanged)
  onDocumentChangedRef.current = onDocumentChanged
  const onSectionChangedRef = useRef(onSectionChanged)
  onSectionChangedRef.current = onSectionChanged
  const onCameraSettledRef = useRef(onCameraSettled)
  onCameraSettledRef.current = onCameraSettled
  const onHistoryChangedRef = useRef(onHistoryChanged)
  onHistoryChangedRef.current = onHistoryChanged
  const apiRefRef = useRef(apiRef)
  apiRefRef.current = apiRef
  // Live-read inside the mount effect below (which depends only on
  // `[wasmScene]` — see its closing dependency array) — the same "prop
  // changes without a remount" pattern every `onXRef` above follows.
  const readOnlyRef = useRef(readOnly)
  readOnlyRef.current = readOnly
  const onMeasurementRef = useRef(onMeasurement)
  onMeasurementRef.current = onMeasurement
  const onFlyChangeRef = useRef(onFlyChange)
  onFlyChangeRef.current = onFlyChange
  const onRescaleArmedRef = useRef(onRescaleArmed)
  onRescaleArmedRef.current = onRescaleArmed
  const onRescaleDismissedRef = useRef(onRescaleDismissed)
  onRescaleDismissedRef.current = onRescaleDismissed
  const onGuidePlacedRef = useRef(onGuidePlaced)
  onGuidePlacedRef.current = onGuidePlaced
  const onCameraDragChangeRef = useRef(onCameraDragChange)
  onCameraDragChangeRef.current = onCameraDragChange
  // View die (docs/design/view-die.md): listeners for the live camera
  // orientation. Component-level so they outlive the big effect's re-runs.
  const cameraOrientationListenersRef = useRef(new Set<(q: [number, number, number, number]) => void>())
  const cameraOrientationRef = useRef<[number, number, number, number]>([0, 0, 0, 1])
  // The pips' listeners for the drawing-plane state, and the signature last
  // published to them (`notifyDrawPlaneState`). Component-level for the same
  // reason as the orientation listeners.
  const drawPlaneStateListenersRef = useRef(new Set<(state: DrawPlaneState | null) => void>())
  const drawPlaneStateKeyRef = useRef<string | null>(null)
  const onHoverSketchRegionChangeRef = useRef(onHoverSketchRegionChange)
  onHoverSketchRegionChangeRef.current = onHoverSketchRegionChange
  const onProjectionChangeRef = useRef(onProjectionChange)
  onProjectionChangeRef.current = onProjectionChange
  const onToolRevertedRef = useRef(onToolReverted)
  onToolRevertedRef.current = onToolReverted
  const onInternalToolChangeRef = useRef(onInternalToolChange)
  onInternalToolChangeRef.current = onInternalToolChange
  const onSampleMaterialRef = useRef(onSampleMaterial)
  onSampleMaterialRef.current = onSampleMaterial
  const onLinkedPaintRef = useRef(onLinkedPaint)
  onLinkedPaintRef.current = onLinkedPaint
  const onSharedShapeEditRef = useRef(onSharedShapeEdit)
  onSharedShapeEditRef.current = onSharedShapeEdit
  const onTapeMeasurePointsRef = useRef(onTapeMeasurePoints)
  onTapeMeasurePointsRef.current = onTapeMeasurePoints
  // Latest context path, readable inside the stable event closures.
  const activeContextRef = useRef<NodeRef[]>(activeContext)
  // This component's own belief about the open COMPONENT session
  // specifically — `null` unless the innermost session frame is one (a
  // component frame is always innermost, kernel-enforced) — resynced from
  // the kernel's own answer inside `applyHistoryChange` (the undo/redo
  // choke point) and `refreshSessionScope` (every open/close/commit) so a
  // session boundary crossed by undo/redo is reconciled rather than
  // assumed. Kept distinct from the generalized stack below because
  // `ViewportApi.explodeSessionInstance`/the "Editing <name>" status text
  // still mean exactly this one thing, unchanged by group sessions.
  const explodeSessionInstanceRef = useRef<bigint | null>(null)
  // The full open session stack, outermost first — mirrors the kernel's own
  // `session_stack()` (docs/design/group-session.md); resynced by
  // `refreshSessionScope`, the generalization of the old single-instance
  // resync. Empty when nothing is open.
  const sessionStackRef = useRef<NodeRef[]>([])
  // The innermost frame's current direct-member scope (any node kind),
  // nodeKey-keyed — the generalization of the old object-id-only session
  // scope now that a group frame's members can be groups/instances too.
  // Picking/selection/marquee/draw-eligibility all scope to exactly this
  // set while a session is open (ARCHITECTURE.md 2.4: inference/snapping is
  // a read-only query and stays unscoped; only EDIT targets are scoped
  // here). `null` when no session is open (no filtering). Exposed via
  // `ViewportApi.sessionMembers` as the flat NodeRef list (not just keys)
  // for the Outliner's session-header row.
  const sessionScopeKeysRef = useRef<Set<string> | null>(null)
  const sessionDirectMembersRef = useRef<NodeRef[] | null>(null)
  // The innermost frame's live scope flattened to LEAF object/instance ids
  // (recursing through any nested member group) — what the renderer's
  // isolation fade (`SceneRenderer.setActiveContext`) and marquee/Select-All
  // actually need to light/include. `explodeSessionObjectIdsRef` predates
  // groups (component members are always plain objects, so it used to be
  // exactly the session's own object scope); it now doubles as the group
  // case's flattened object-leaf set, and `sessionInstanceIdsRef` is new (a
  // component session never has instance members, so it holds an empty Set
  // for that kind — `refreshSessionScope` always writes a real Set for both,
  // never `null`, while a session is open; `_applyIsolation` treats an empty
  // set and `null` identically once `explodeSessionObjectIdsRef` is
  // non-null, so this is not a behavior change from the pre-unification
  // component-only `null`).
  const explodeSessionObjectIdsRef = useRef<Set<bigint> | null>(null)
  const sessionInstanceIdsRef = useRef<Set<bigint> | null>(null)
  // Per-group-id cache of what `runOpenGroupSession` captured right before
  // hiding the group: its display label, unreadable through `group_name`
  // once hidden (finding 2, group-session.md: this used to also cache a
  // top-level-node-key baseline for `computeGroupSessionScope`'s diff — the
  // baseline is gone, now that scope comes from the kernel's own live
  // `session_members()` instead). Entries are never evicted (closing a
  // session leaves a harmless stale entry; document-scoped, not a real leak)
  // — a fresh document clears the whole map (`notifyLoaded`).
  const groupSessionInfoRef = useRef<Map<bigint, { label: string }>>(new Map())
  // The last session stack pushed to the parent — dedupes the
  // onSessionChange callback now that the scope re-derives on every commit
  // while a session is open, not only at boundaries.
  const lastPushedSessionRef = useRef<{ node: NodeRef; label: string }[]>([])
  // Latest selected ids, readable inside the stable event closures.
  const selectedIdsRef = useRef<NodeRef[]>(selectedIds)
  // The Move and Rotate guide target: the selected guide when it is the
  // whole selection. Any other selected guides are carried with the nodes
  // (Move so far).
  const guideTarget = soleGuideTarget(selectedGuides, selectedIds.length, selectedAnnotations.length)
  const selectedGuideRef = useRef<bigint | null>(guideTarget)
  const guidesCarried = carriedGuides(selectedGuides, selectedIds.length, selectedAnnotations.length)
  const carriedGuidesRef = useRef<readonly bigint[]>(guidesCarried)
  // Latest selected guides and annotations, for Invert Selection.
  const selectedGuidesRef = useRef(selectedGuides)
  selectedGuidesRef.current = selectedGuides
  const selectedAnnotationsRef = useRef(selectedAnnotations)
  selectedAnnotationsRef.current = selectedAnnotations
  // Latest current material id for the Paint tool.
  const currentMaterialIdRef = useRef<bigint>(currentMaterialId)
  // Polygon's last-used side count — session-lived across tool re-selection
  // (design §1: "the last-used side count persists for the session"),
  // mirroring how currentMaterialIdRef persists Paint's material.
  const polygonSidesRef = useRef<number>(DEFAULT_POLYGON_SIDES)
  // How the in-flight Select click combines with the selection — read off
  // the press's modifiers (`selectModeFor`) and consumed by handleSelect.
  const selectModeRef = useRef<SelectMode>('replace')

  // Expose tool switch and undo/redo triggers to parent via ref-based mechanism
  const activeToolPropRef = useRef(activeToolProp)
  activeToolPropRef.current = activeToolProp

  const toolControllerRef = useRef<ToolController | null>(null)
  /** Re-evaluate the transform tools' hover highlight (`refreshAcquireHover`
   *  in the setup effect) — for the selection effects outside it. */
  const refreshAcquireHoverRef = useRef<((ray?: Ray, force?: boolean) => void) | null>(null)
  const wasmSceneRef = useRef<WasmScene>(wasmScene)
  wasmSceneRef.current = wasmScene

  const sceneRendererRef = useRef<SceneRenderer | null>(null)
  const scheduleRenderRef = useRef<() => void>(() => { /* filled in effect */ })
  /** Rebuilds the part-axes overlay from the current selection and context (filled in effect). */
  const rebuildPartAxesRef = useRef<() => void>(() => { /* filled in effect */ })
  // The drawing-plane cue layer is created inside the setup effect's closure
  // (keyed to `wasmScene`); this ref lets the separate activeContext-change
  // effect below reach it too, to clear a stale cue on context change
  // (Blocker 3, the sketch-planes design §6 bullet 1).
  const drawPlaneCueLayerRef = useRef<DrawPlaneCueLayer | null>(null)
  const faceCueLayerRef = useRef<FaceCueLayer | null>(null)
  // The held-pointer replay after a mutation (`queueMutationReplay`, filled in
  // the setup effect). The activeContext effect calls it so a parked pointer's
  // face cue follows an editing-context change without a mouse move.
  const queueMutationReplayRef = useRef<(() => void) | null>(null)
  const updateFaceCueRef = useRef<((tool: Tool) => void) | null>(null)

  // Tool instances are created inside the effect, but we need to be able to
  // switch them from outside (via activeToolProp). Use a ref for the switch fn.
  const switchToolRef = useRef<((toolName: string) => void) | null>(null)

  // The tool-switch effect's last-applied guard (see `shouldSkipToolSwitch`'s
  // doc comment): the `activeToolSeqProp` value as of the last run that
  // actually invoked `switchToolRef`, so a later run can tell an explicit
  // forced reapply (the seq bumped) apart from an echoed prop update that
  // merely re-reports a transition the tool controller already made.
  const lastAppliedToolSeqRef = useRef<number | undefined>(undefined)
  // The `toolName` argument `switchToolRef` was last invoked with — set on
  // EVERY invocation (prop-driven switch, internal handoff, Escape revert,
  // one-shot), inside `switchToolRef.current` itself below. This, NOT
  // `toolController.activeToolName`, is what the guard compares the
  // requested name against: Orbit/Pan/Zoom/Zoom Window/default all call
  // `toolController.resetToSelect()` (see the switch body), so the
  // controller reads 'Select' while one of those camera tools is active —
  // comparing against the controller's name made the guard fire for a
  // completely unrelated later switch TO 'Select' (e.g. the rail's Select
  // button while Orbit is active), skipping the entire switch body and
  // leaving the viewport wedged in camera mode while the rail showed
  // Select.
  const lastAppliedToolNameRef = useRef<string | undefined>(undefined)

  // Last pointer ray + viewport params cached so key-driven re-lock can
  // immediately re-resolve snap without waiting for the next pointer move.
  const lastRayRef = useRef<{ ray: import('./math').Ray; viewportH: number; basis: ApertureBasis } | null>(null)

  // Last pointer NDC position, captured on every `onPointerMove` regardless of
  // any early-return below it (camera-nav mode, button held, ...) — unlike
  // `lastRayRef` this exists purely so a document mutation with NO subsequent
  // pointer move (undo/redo/delete/tool-commit) can still re-evaluate the
  // sketch-hover probe against "wherever the cursor actually is" instead of
  // leaving it stale until the next real move ( Follow-up:).
  // `null` until the pointer has entered the viewport at least once.
  const lastPointerNdcRef = useRef<{ ndcX: number; ndcY: number } | null>(null)

  // True when a camera-navigation tool (Orbit/Pan/Zoom) is active.
  // Used inside the mount-effect pointer handlers to suppress geometry routing.
  const cameraModeRef = useRef(false)
  // Hidden object/instance id sets — used to filter pick results so hidden
  // objects can't be accidentally selected through a click.
  const hiddenObjectIdsRef = useRef<Set<bigint>>(new Set())
  const hiddenInstanceIdsRef = useRef<Set<bigint>>(new Set())

  useEffect(() => {
    const container = containerRef.current
    if (container === null) return
    const el: HTMLDivElement = container
    // Anchor absolutely-positioned overlays (WebGL-loss / unavailable messages).
    el.style.position = 'relative'

    // ------------------------------------------------------------------ renderer
    //
    // GPU triage first (gpuCapability.ts): one throwaway probe context decides
    // hardware vs software GL, which picks the constructor's antialias flag and
    // the pixel-ratio cap — on llvmpipe/SwiftShader every fragment is CPU-shaded,
    // so both are direct fill-rate wins.
    //
    // WebGL2 context creation can then still fail outright — WebKitGTK with no
    // GPU path, or Chrome 137+ on a machine with acceleration off (Chrome removed
    // its software fallback). three throws in that case; catch it and show
    // environment-specific guidance instead of an unhandled error + blank grey
    // panel, then bail out of setup.
    const gpuProfile = sessionRenderProfile()
    let renderer: THREE.WebGLRenderer
    try {
      renderer = new THREE.WebGLRenderer({ antialias: gpuProfile.antialias })
    } catch (err) {
      console.error('[viewport] WebGL2 renderer creation failed:', err)
      const message = webglUnavailableMessage(currentGpuEnvironment())
      el.appendChild(buildViewportOverlay(message.title, message.lines))
      return () => {
        el.style.position = ''
        el.replaceChildren()
      }
    }
    renderer.setPixelRatio(Math.min(window.devicePixelRatio, gpuProfile.maxPixelRatio))
    // Software rasterizer: say so once (ever), quietly — the degrade above is
    // already active; the notice only sets expectations for large models.
    let softwareNotice: HTMLDivElement | null = null
    if (gpuProfile.software) {
      console.info(
        `[viewport] software WebGL detected (${gpuProfile.rendererString || 'renderer string unavailable'})` +
          ' — antialias off, pixel ratio capped at 1',
      )
      if (shouldShowSoftwareNotice()) {
        softwareNotice = buildSoftwareNotice(() => {
          softwareNotice?.remove()
          softwareNotice = null
        })
        el.appendChild(softwareNotice)
      }
    }
    // The single resolved-theme read for this mount: `getResolvedTheme()`
    // queries `matchMedia` when the setting is 'auto', so it is read ONCE
    // here (not re-read at every one-time init call below) and kept current
    // by `subscribeTheme` below for the clear color/light rig/grid/axes,
    // which only need to react to an EXPLICIT Settings > Theme change (that
    // subscription's own event). The per-frame annotation billboards read
    // `readAppliedTheme()` directly instead (see the `updateAnnotationBillboards`
    // call below) — `subscribeTheme` alone would miss an OS-level
    // `prefers-color-scheme` flip while 'auto' is in effect, since that flip
    // never fires the settings-change subscription.
    let currentTheme: ResolvedTheme = getResolvedTheme()
    // The document's view style, when it has one: its backdrop replaces
    // the theme's clear color and ground tint (`setViewStyle`).
    let viewStyle: ViewStyleColors | null = null
    const rgb = (c: [number, number, number]): number => (c[0] << 16) | (c[1] << 8) | c[2]
    function applyBackdrop(): void {
      if (viewStyle === null) {
        renderer.setClearColor(CANVAS_CLEAR_COLOR[currentTheme])
        return
      }
      renderer.setClearColor(rgb(viewStyle.sky ?? viewStyle.background))
    }
    applyBackdrop()
    renderer.setSize(el.clientWidth, el.clientHeight)
    el.appendChild(renderer.domElement)

    const threeScene = new THREE.Scene()

    // Shop Mode's gradient backdrop opt-in (`background` prop's doc comment
    // above) — a `scene.background` texture, never touched when `background`
    // is 'editor-default' (the default): `threeScene.background` stays
    // three's own `null`, so the flat `renderer.setClearColor` clear color
    // above is exactly what paints, unchanged from before this prop existed.
    // NO renderer alpha/transparent-canvas approach — a WebGL alpha context
    // is a real mobile compositing cost, and every other overlay in this app
    // already assumes an opaque canvas.
    let shopGradientTexture: THREE.CanvasTexture | null = null
    function applyShopGradientBackground(): void {
      if (background !== 'shop-gradient') return
      const next = buildShopGradientTextureFromToken()
      if (next === null) return
      shopGradientTexture?.dispose()
      shopGradientTexture = next
      threeScene.background = shopGradientTexture
    }
    applyShopGradientBackground()

    // CameraRig owns BOTH a perspective and an orthographic camera and keeps
    // them pose-synchronized (docs/design/camera.md §1); `camera` is always
    // whichever is currently live (`rig.active`), reassigned by
    // `toggleProjection` below. Kept as its own binding (rather than every
    // call site reading `rig.active` directly) so the ~100 existing
    // raycasting/render/pose call sites throughout this effect needed NO
    // change beyond this declaration and the projection-specific ones this
    // effort converts explicitly.
    const rig = new CameraRig(el.clientWidth / el.clientHeight, MOUNT_LIMITS.near, MOUNT_LIMITS.far)
    let camera: THREE.PerspectiveCamera | THREE.OrthographicCamera = rig.active
    // The WORLD-LENGTH view state (docs/design/camera.md §1, cameraDepth.ts):
    // `far` sizes the grid footprint and axes half-length, `maxDistance`
    // bounds the dolly-out, and `syncWorldLengthViewState` scales all of it
    // in lockstep with a Zoom Extents fit or a Tape Measure rescale. The
    // camera's OWN clip planes and the dolly-in floor are derived from it
    // per frame (`applyClipPlanes`) rather than being this state: the
    // floor is a near-absolute `zoomFloorFor(far)` (1 mm at mount scale)
    // and `near`/`far` follow the eye→target distance, so a 5 cm detail of
    // a 30 m model is reachable and renders without z-fighting — the
    // "can't zoom in any further / orbit swings wildly" bug was the old
    // model-scale `minDistance` floor doing exactly what it said.
    let worldLimits: CameraViewLimits = { ...MOUNT_LIMITS, minDistance: zoomFloorFor(MOUNT_LIMITS.far) }
    /** The home eye position at `scale`× the meter-scale 3/4 offset (target at the origin). */
    function homeEye(scale: number): [number, number, number] {
      return [HOME_EYE_OFFSET[0] * scale, HOME_EYE_OFFSET[1] * scale, HOME_EYE_OFFSET[2] * scale]
    }
    // Person-scale default: frames a ~2–3 m region; classic SketchUp 3/4 angle.
    // Distance ≈ 4.7 m; a 1.8 m figure reads as substantial, not dwarfed.
    // Scaled down for small-scale display units (cm/mm/inches imply a small
    // model — see homeFramingScale); the direction is always the same 3/4 view.
    // `HOME_EYE_OFFSET` (math.ts) is the single source `MOUNT_FIT_DISTANCE`
    // is also derived from — see its doc comment (delta-review Finding 3).
    const homeScale = homeFramingScale(getLengthUnit())
    rig.perspective.position.set(...homeEye(homeScale))
    rig.perspective.up.set(0, 0, 1)
    rig.perspective.lookAt(0, 0, 0)

    /**
     * The `ApertureBasis` (math.ts) every `snapService.resolve` call site
     * below builds from, instead of a raw `camera.fov` — projection-aware
     * (docs/design/camera.md §1, "Snap aperture"): a cone under perspective,
     * a constant-world-radius cylinder under parallel projection (no
     * distance parameter needed — `CameraRig.apertureBasis`'s own doc).
     * The tools' boundary pick ring reads the same basis (`setPickAperture`,
     * pickPolicy.ts), so it is handed over on every build.
     */
    function apertureBasis(): ApertureBasis {
      const basis = rig.apertureBasis(el.clientHeight)
      setPickAperture(basis, el.clientHeight)
      return basis
    }

    // Lights: theme-aware intensities (sceneLook.ts).
    const initialRig = MODEL_LIGHT_RIG[currentTheme]
    const ambient = new THREE.AmbientLight(0xffffff, initialRig.ambient)
    threeScene.add(ambient)
    const dirLight = new THREE.DirectionalLight(0xffffff, initialRig.directional)
    dirLight.position.set(...MODEL_SUN_POSITION)
    threeScene.add(dirLight)

    // Ground plane: an effectively-infinite, zoom-adaptive shader grid
    // (`InfiniteGrid.ts`) plus the world origin axes (named group so View ▸
    // Axes can toggle both,  / Follow-up:). `originAxes` is
    // `let`, not `const`: rebuilt on a theme change (static vertex-color
    // geometry, not a material .color that can just be reassigned) — the
    // grid, in contrast, only needs a cheap uniform write via `setColors()`.
    // `axesHalfLength` tracks the CURRENT (possibly rescaled — see
    // `applyRescaleToView`) half-length passed to every `buildOriginAxes`
    // rebuild, theme swaps included, so a rescale's lengthening survives a
    // later theme change instead of silently resetting to the default.
    let axesHalfLength = AXIS_HALF_LENGTH_DEFAULT
    let originAxes = buildOriginAxes(getResolvedTheme(), axesHalfLength)
    // `showAxes` prop's doc comment: applied HERE, at construction, not via
    // a post-mount imperative call. `set_axes_snappable` only called when
    // actually suppressing axes — the editor's default `showAxes` (true)
    // issues NO extra kernel call at all, matching this prop's "byte-
    // identical editor default" contract exactly (rather than relying on
    // a redundant `true` call being a provable no-op).
    originAxes.visible = showAxes
    if (!showAxes) wasmScene.set_axes_snappable(false)
    updateAxisResolution(originAxes, el.clientWidth, el.clientHeight)
    // Seed every other fat-line material (sketch edges, tool-preview
    // rubber-bands) at the initial canvas size too — mirrors the axes call
    // just above. Kept current on resize below; no longer walked every
    // render frame (see fatLine.ts's module doc comment).
    updateFatLineResolutions(el.clientWidth, el.clientHeight)
    threeScene.add(originAxes)
    // Part axes (View ▸ Part Axes): the frame of the selected or edited
    // component. `partAxesRoot` is a stable container so the print pass can
    // hide it by reference; its child group is rebuilt on a selection,
    // document, session, or theme change and rescaled every rendered frame.
    const partAxesRoot = new THREE.Group()
    partAxesRoot.name = 'PartAxesRoot'
    partAxesRoot.visible = getShowPartAxes()
    threeScene.add(partAxesRoot)
    let partAxesGroup: THREE.Group | null = null
    const initialGridColors = GROUND_GRID_COLORS[currentTheme]
    // `originAxes.visible` (set from `showAxes` just above) seeds the grid's
    // own through-origin-line suppression so the two start in sync;
    // `setAxesVisible` (the live Settings > Axes toggle, unaffected by this
    // prop) keeps them in sync from then on.
    const infiniteGrid = new InfiniteGrid(initialGridColors.ground, initialGridColors.minor, initialGridColors.major, originAxes.visible)
    // `showGrid` prop's doc comment.
    infiniteGrid.mesh.visible = showGrid
    threeScene.add(infiniteGrid.mesh)
    // The ground's colors: the theme's, or the view style's ground over
    // the theme's line colors — and no fill at all for a style without a
    // ground, where the lines alone draw over the backdrop.
    function applyGridColors(): void {
      const gridColors = GROUND_GRID_COLORS[currentTheme]
      const ground = viewStyle === null ? gridColors.ground : viewStyle.ground === null ? gridColors.ground : rgb(viewStyle.ground)
      infiniteGrid.setColors(ground, gridColors.minor, gridColors.major)
      infiniteGrid.setGroundFilled(viewStyle === null || viewStyle.ground !== null)
    }

    function disposeOriginAxes(group: THREE.Group): void {
      group.traverse((child) => {
        // Line2 (fat axes) extends Mesh, not LineSegments — match both so the
        // fat-line geometry+material are actually released.
        if (child instanceof THREE.LineSegments || child instanceof Line2) {
          child.geometry.dispose()
          if (child.material instanceof THREE.Material) child.material.dispose()
        }
      })
    }

    // Shared dispose+rebuild used both by live theme reactivity (below) and
    // by `applyRescaleToView`: rebuilds `originAxes` at `theme` and whatever
    // `axesHalfLength` currently is (a rescale updates that variable BEFORE
    // calling this), preserving visibility across the rebuild either way.
    function rebuildOriginAxes(theme: 'light' | 'dark'): void {
      const wasVisible = originAxes.visible
      threeScene.remove(originAxes)
      disposeOriginAxes(originAxes)
      originAxes = buildOriginAxes(theme, axesHalfLength)
      updateAxisResolution(originAxes, el.clientWidth, el.clientHeight)
      originAxes.visible = wasVisible
      threeScene.add(originAxes)
      rebuildPartAxes()
    }

    // Live theme reactivity: Settings > Theme can change at any time while
    // the viewport is mounted, so the clear color, light rig, and ground
    // plane need to follow it without a reload — everything else in the app
    // (CSS variables) already updates live via `data-theme`. It waits for a
    // print pass to finish: a print does not depend on the theme.
    let themeUnsubscribed = false
    function applyTheme(): void {
      if (themeUnsubscribed) return
      const theme = getResolvedTheme()
      currentTheme = theme
      applyBackdrop()
      const rig = MODEL_LIGHT_RIG[theme]
      ambient.intensity = rig.ambient
      dirLight.intensity = rig.directional
      sceneRendererRef.current?.setReflectionStrength(REFLECTION_STRENGTH[theme])
      applyGridColors()
      rebuildOriginAxes(theme)
      applyShopGradientBackground()
      // The edit-context dim opacity is theme-tuned too (component-edit-
      // parity.md Finding 2) — re-apply it so a context already active when
      // the toggle fires reads correctly right away.
      sceneRendererRef.current?.refreshThemeDependentIsolation()
      // A face cue resting under the pointer re-reads its theme-tuned tint
      // (its rebuild key carries the theme).
      const themedTool = toolControllerRef.current?.activeTool
      if (themedTool !== undefined) updateFaceCueRef.current?.(themedTool)
      scheduleRenderRef.current()
    }
    const unsubscribeTheme = subscribeTheme(() => afterPrintPasses(applyTheme))

    // ------------------------------------------------------------------ scene renderer
    // Built when a reflective face first needs it, never at mount.
    const reflectionEnvironment = createReflectionEnvironment(renderer)
    const sceneRenderer = new SceneRenderer(threeScene, wasmScene, {
      ...appSceneEnv(),
      reflectionEnvironment: reflectionEnvironment.get,
    })
    sceneRenderer.setReflectionStrength(REFLECTION_STRENGTH[currentTheme])
    sceneRendererRef.current = sceneRenderer
    // A selected thing that is locked (or sits inside something locked)
    // draws its edges red instead of orange.
    sceneRenderer.setFrozenResolver((kind, id) => {
      try {
        return wasmScene.node_frozen(kind === 'object' ? 0 : 2, id) !== undefined
      } catch {
        return false
      }
    })
    sceneRenderer.onUnrenderable = () =>
      onToastRef.current?.(t`Part of this file can't be drawn, so it was left out. The rest of the model is unaffected.`)
    sceneRenderer.setRealisticMaterials(currentRealisticMaterials())
    // Initial refresh (empty scene is fine — just populates nothing)
    sceneRenderer.refresh()
    sceneRenderer.refreshGuides()
    sceneRenderer.refreshAnnotations()

    // Live unit reactivity: Settings > Units can change at any time while
    // the viewport is mounted, and every dimension's DISPLAYED measurement
    // is computed app-side from the current unit (docs/design/
    // dimensions-text.md — "changing units re-labels every dimension, like
    // SketchUp") — nothing else about the document changed, so nothing else
    // would otherwise trigger a re-render of the annotation text.
    const unsubscribeLengthUnit = subscribeLengthUnit(() => {
      sceneRenderer.refreshAnnotations()
      // A frozen Tape Measure reading is kept as meters, so it re-shows in
      // the new units and precision (typed or blocked text is left as is).
      const activeTool = toolControllerRef.current?.activeTool
      if (activeTool instanceof TapeMeasureTool) activeTool.refreshLengthReadout()
      scheduleRenderRef.current()
    })

    // Non-destructive section plane (DESIGN §2) — a
    // three.js clip, not a kernel/document entity. Session-only for the
    // lifetime of this mounted viewport; never serialized, never undo-wired.
    // Requires local clipping on the renderer even before a section is ever
    // placed — the flag itself has no cost when no material sets
    // `clippingPlanes` (see WebGLRenderer.render's cheap early-out).
    renderer.localClippingEnabled = true
    const sectionManager = new SectionManager()

    // ------------------------------------------------------------------ cue layer
    const cueLayer = new CueLayer()
    // Made further down, once the camera helpers they need exist.
    let deviceNavigator: DeviceNavigator | null = null
    let navigationMarksGroup: THREE.Group | null = null
    threeScene.add(cueLayer.group)

    // Drawing-plane cue at the cursor (view-die design §4): a leaned-to
    // face's outline or the small patch, from the draw tool's plane state.
    // Purely visual — see DrawPlaneCueLayer.ts's module doc.
    const drawPlaneCueLayer = new DrawPlaneCueLayer()
    threeScene.add(drawPlaneCueLayer.group)
    drawPlaneCueLayerRef.current = drawPlaneCueLayer
    // The face a click would act on, lit while a tool is idle over it
    // (`Tool.hoverFace`, OW-14). Purely visual — see FaceCueLayer.ts.
    const faceCueLayer = new FaceCueLayer()
    threeScene.add(faceCueLayer.group)
    faceCueLayerRef.current = faceCueLayer
    const outlineThroughPose = (loop: ArrayLike<number>, instance: bigint | null, member: bigint | null = null): Float32Array | null => {
      if (instance === null) return new Float32Array(loop)
      // A leaf member is drawn at its placement's pose (outer instance pose
      // times its definition-local pose); `null` there means the placement
      // is ambiguous, so no outline rather than a misplaced one.
      const placed = member === null ? undefined : sceneRenderer.memberPlacementPose(member, instance)
      if (placed === null) return null
      const pose = placed ?? wasmScene.instance_pose(instance)
      return pose === undefined ? null : mapThroughPose(loop, pose)
    }
    const faceCueSource: FaceCueSource = {
      faceTriangles: (o, f, i) => sceneRenderer.faceTrianglePositions(o, f, i),
      regionTriangles: (sk, r, i) => sceneRenderer.regionTrianglePositions(sk, r, i),
      faceOutline: (o, f, i) => outlineThroughPose(wasmScene.face_boundary(o, f), i, i === null ? null : o),
      regionOutline: (sk, r, i) => outlineThroughPose(wasmScene.region_boundary(sk, r), i),
    }
    /** Re-light (or clear) the face cue from the tool's own answer. */
    function updateFaceCue(tool: Tool): void {
      faceCueLayer.update(tool.hoverFace?.() ?? null, faceCueSource)
    }
    updateFaceCueRef.current = updateFaceCue
    // The held-pointer replay after a document mutation (`queueMutationReplay`):
    // one queued at a time, none after teardown (`queueHoverRepick` shares
    // the teardown flag).
    let mutationReplayQueued = false
    let mutationReplayDisposed = false
    // One `queueAdmitVisibleModel` microtask at a time.
    let modelAdmitQueued = false

    // The cursor cue for a tool's plane state (view-die design §4): only the
    // five draw tools report one (`Tool.drawPlaneState`). Called after the
    // active tool's own state update (`onPointerMove` / `onKey`) so a
    // just-changed lock, pin or hover is reflected.
    function queryDrawPlaneCue(tool: Tool): PlaneCueSpec | null {
      return planeCueFor(tool.drawPlaneState?.() ?? null)
    }
    /** Refresh both pointer-following cues from the tool's state: the
     *  drawing-plane cue and the face cue (`Tool.hoverFace`). */
    function updatePointerCues(tool: Tool): void {
      drawPlaneCueLayer.update(queryDrawPlaneCue(tool))
      updateFaceCue(tool)
    }

    // ---- The view die's pips (view-die design §3): state, clicks, changes.
    function getDrawPlaneState(): DrawPlaneState | null {
      return toolController.activeTool.drawPlaneState?.() ?? null
    }
    /** Whether the key router would hand `key` to the tool's capturing
     *  branch (a gesture under way) rather than the idle fallthrough. */
    function toolCapturesKey(tool: Tool, key: string): boolean {
      return 'capturesKey' in tool
        ? (tool as { capturesKey(key: string): boolean }).capturesKey(key)
        : 'capturingInput' in tool && (tool as { capturingInput(): boolean }).capturingInput()
    }
    function pipContext(tool: Tool, pip: PlanePip): PipContext {
      const key = pipArrowKey(pip)
      return {
        state: tool.drawPlaneState?.() ?? null,
        pinnable: tool.pinnablePlane?.() ?? null,
        customPlane: tool.customPipPlane?.() ?? null,
        // Read only by a click. Asking the tool can end a stale retype window
        // and write the measurement box, which the die's render-time
        // `pipEnabled` and `pipWillRelease` must never do.
        get capturing() { return key !== null && toolCapturesKey(tool, key) },
        frame: getDrawingAxes(wasmScene),
        readOnly: readOnlyRef.current,
        arrowReleases: key !== null && (tool.planeKeyReleases?.(key) ?? false),
      }
    }
    function pipEnabled(pip: PlanePip): boolean {
      return pipEnabledFor(pip, pipContext(toolController.activeTool, pip))
    }
    function pipWillRelease(pip: PlanePip): boolean {
      return pipWillReleaseFor(pip, pipContext(toolController.activeTool, pip))
    }
    function pipClick(pip: PlanePip): void {
      const tool = toolController.activeTool
      const ctx = pipContext(tool, pip)
      const action = pipClickAction(pip, ctx)
      if (action.kind === 'none') return
      // Before the action: what the tool was doing when the pip was clicked.
      const capturing = ctx.capturing
      if (action.kind === 'togglePin') {
        // The pinned pip: release, as a Shift press would.
        tool.togglePlanePin?.()
      } else if (action.kind === 'pinCustom') {
        // Pin the custom candidate, or release the pin.
        tool.pinCustomCandidate?.()
      } else {
        // The arrow key's own handler, at whatever stage the tool is in (the
        // key router's `activeTool.onKey`). The event is built, never
        // dispatched: nothing else on the page sees a key, and focus stays
        // where it is.
        tool.onKey(new KeyboardEvent('keydown', { key: action.key }))
      }
      // The refresh the key router does after the same key. The pointer is
      // on the pip, off the canvas, so there is no hover to replay: the
      // held-pointer replay declines, and a gesture's preview follows on the
      // pointer's return.
      if (!capturing && followsViewPlane(tool)) reResolveAtHeldPointer()
      updatePointerCues(tool)
      reportToolHint()
      scheduleRender()
      notifyDrawPlaneState()
    }
    function orbitBlocked(): boolean {
      const name = toolController.activeToolName
      return name === 'Position Camera' || name === 'Look Around' || name === 'Walk'
    }
    function drawPlaneStateSignature(state: DrawPlaneState | null): string {
      // The die also hears about orbiting going on and off through this.
      // oxlint-disable-next-line lingui/no-unlocalized-strings -- change-detection keys, not copy
      if (state === null) return orbitBlocked() ? 'none|no-orbit' : 'none'
      const n = state.plane.normal.map((c) => c.toFixed(6)).join(',')
      const releases = PLANE_PIPS.map((pip) => (pipWillRelease(pip) ? 1 : 0)).join('')
      return `${state.pip}|${state.hold}|${n}|${pipEnabled('custom') ? 1 : 0}|${releases}`
    }
    // One refresh when the custom pip's candidate expires, so a pointer
    // resting on the pip does not leave it looking clickable.
    let customPipExpiryTimer: ReturnType<typeof setTimeout> | null = null
    function scheduleCustomPipExpiry(): void {
      if (customPipExpiryTimer !== null) clearTimeout(customPipExpiryTimer)
      customPipExpiryTimer = null
      const ttl = toolController.activeTool.customPipTtl?.() ?? null
      if (ttl === null) return
      customPipExpiryTimer = setTimeout(() => {
        customPipExpiryTimer = null
        notifyDrawPlaneState()
      }, ttl + 1)
    }
    function notifyDrawPlaneState(): void {
      const listeners = drawPlaneStateListenersRef.current
      if (listeners.size === 0) return
      scheduleCustomPipExpiry()
      const state = getDrawPlaneState()
      const key = drawPlaneStateSignature(state)
      if (key === drawPlaneStateKeyRef.current) return
      drawPlaneStateKeyRef.current = key
      for (const cb of listeners) cb(state)
    }
    function subscribeDrawPlaneState(cb: (state: DrawPlaneState | null) => void): () => void {
      drawPlaneStateListenersRef.current.add(cb)
      const state = getDrawPlaneState()
      drawPlaneStateKeyRef.current = drawPlaneStateSignature(state)
      cb(state)
      return () => { drawPlaneStateListenersRef.current.delete(cb) }
    }

    // Preview group shared by tools
    const previewGroup = new THREE.Group()
    previewGroup.name = 'Preview'
    threeScene.add(previewGroup)
    // Inside a component session, the geometry ghosts a tool draws into
    // `previewGroup` are drawn again through every other placement of the
    // definition (siblingPreview.ts, ARCHITECTURE.md 2.11), so a drag shows
    // on every copy as the commit will. Its own scene-level group: a tool's
    // `clearPreview` disposes what it finds under the preview group, and
    // the mirrors share the ghosts' geometry. Synced before each render.
    // What View ▸ Hide Rest of Model hides right now (`updateHideRest`).
    let hiddenRest: HiddenIds = NO_REST
    const siblingPreviewGroup = new THREE.Group()
    siblingPreviewGroup.name = 'SiblingPreview'
    threeScene.add(siblingPreviewGroup)
    const siblingPreview = new SiblingPreviewMirror({
      source: previewGroup,
      root: siblingPreviewGroup,
      frames: () => wasmScene.session_sibling_frames(),
      // Read again when the entered instance or the placement list changes
      // under a gesture (undo/redo across a session boundary, a placement
      // created or deleted); `invalidate()` below covers what this cannot
      // see — a visibility, tag, or isolation change, any document change.
      fingerprint: () =>
        `${wasmScene.explode_session_instance() ?? ''}|${Array.from(wasmScene.session_placements()).join(',')}`,
    })

    /**
     * The session-scope nodeKey filter `resolvePickToSelectable` should
     * apply for a pick resolved against `ctx` — only at the TOP-LEVEL
     * resolution (`ctx` empty). Once an object/K1-K2-instance context is
     * already pushed on top of a session, `resolvePickToSelectableUnscoped`
     * resolves picks through ITS OWN in-context branches (definition
     * members, or "nothing" for an object context) — those nodes are never
     * top-level session members themselves, so applying the outer session's
     * top-level scope there would wrongly reject every in-context pick
     * whenever a session happens to sit beneath it (mutual exclusion no
     * longer holds now that an object context can coexist with a session).
     */
    function sessionScopeFor(ctx: NodeRef[]): Set<string> | null {
      return ctx.length === 0 ? sessionScopeKeysRef.current : null
    }

    // ------------------------------------------------------------------ snap + tool
    const snapService = new SnapService(wasmScene)

    // Scratch vector reused for the camera-forward axis (avoids per-pick alloc).
    const cameraForwardV = new THREE.Vector3()

    /** Everything the shared selection resolver needs from this Viewport: the
     * scene pickers, the active editing context, an object→node resolver
     * (context-scoped + hidden-filtered), and the live camera forward/far for
     * the axial depth bound. Rebuilt per pick so it always reads live state. */
    function selectionDeps(): ResolveDeps {
      camera.getWorldDirection(cameraForwardV)
      return {
        scene: wasmScene as unknown as SelectScene,
        context: activeContextRef.current,
        // Inside an entered object (double-click a solid) the object itself
        // is not click-selectable, but the shapes drawn on it are — the same
        // eligibility the draw tools use for that context.
        imprintEligible: faceDrawEligible,
        resolveObject: (objectId, instanceId) => {
          if (isPickHidden(hiddenObjectIdsRef.current, hiddenInstanceIdsRef.current, objectId, instanceId)) return null
          return resolvePickToSelectable(
            wasmScene, objectId, activeContextRef.current, instanceId, sessionScopeFor(activeContextRef.current),
          )
        },
        // A line drawn inside a component names its placement, not an
        // object: the same chain walk from the instance. Only the top level
        // and a group context select a whole instance; inside an instance
        // context only its own members are selectable.
        resolveInstance: (instanceId) => {
          if (hiddenInstanceIdsRef.current.has(instanceId)) return null
          const ctx = activeContextRef.current
          if (ctx.length > 0 && ctx[ctx.length - 1].kind !== 'group') return null
          // With an instance given, the chain starts at it; the object id
          // is never read.
          return resolvePickToSelectable(wasmScene, 0n, ctx, instanceId, sessionScopeFor(ctx))
        },
        cameraForward: [cameraForwardV.x, cameraForwardV.y, cameraForwardV.z],
        cameraFar: camera.far,
        memoKey: `${sceneRenderer.getRenderMode()}|${hiddenInstanceIdsRef.current.size}|${hiddenObjectIdsRef.current.size}|${sessionScopeKeysRef.current === null ? '' : [...sessionScopeKeysRef.current].join(',')}`,
        worldPerPixelAt: (p) =>
          rig.worldPerPixel(camera.position.distanceTo(new THREE.Vector3(p[0], p[1], p[2])), el.clientHeight),
        facesOcclude: sceneRenderer.getRenderMode() === 'shaded',
        drawnPointVisible: (p) => drawnPointVisible(p, drawnVisibilityDeps()),
        scopeActive: selectionScopeActive(
          sceneRenderer.getRenderMode(), activeContextRef.current.length, sessionScopeKeysRef.current !== null,
        ),
      }
    }

    /** The deps of the drawn-visibility rule (`drawnVisibility.ts`), built live
     * per call from the camera, the rig, the renderer's face meshes and the
     * kernel's render-mode-blind face pick. */
    function drawnVisibilityDeps(): DrawnVisibilityDeps {
      return {
        camera,
        facesOcclude: sceneRenderer.getRenderMode() === 'shaded',
        worldPerPixelAt: (p) =>
          rig.worldPerPixel(camera.position.distanceTo(new THREE.Vector3(p[0], p[1], p[2])), el.clientHeight),
        nearestFaceDepth: (o, d) => {
          const pick = wasmScene.pick_face_geometry(o[0], o[1], o[2], d[0], d[1], d[2])
          if (pick === undefined) return null
          try {
            return pick.depth()
          } finally {
            pick.free()
          }
        },
        faceMeshes: () => sceneRenderer.faceMeshes(),
        nearestFace: (o, d) => {
          const pick = wasmScene.pick_face_geometry(o[0], o[1], o[2], d[0], d[1], d[2])
          if (pick === undefined) return null
          let object: bigint, face: bigint, instance: bigint | undefined, depth: number
          try {
            object = pick.object()
            face = pick.face()
            instance = pick.instance()
            depth = pick.depth()
          } finally {
            pick.free()
          }
          const normal = worldFaceNormal(wasmScene, object, face, instance ?? null)
          // No normal (stale handle): a zero normal never takes the shortcut,
          // so the cast decides.
          return { depth, normal: normal ?? [0, 0, 0], owner: { object, instance } }
        },
        sectionActive: () => sceneRenderer.getSectionClipPlanes().length > 0,
        ownerWritesDepth: ({ object, instance }) => {
          const meshes = sceneRenderer.faceMeshesForOwner(object, instance)
          return meshes !== null && meshes.every(meshWritesDepth)
        },
      }
    }

    // The Select click: resolve the snap+ray to a selectable node through the
    // SAME shared resolver the drag-move arm uses (`pickTransformableUnderCursor`),
    // so click, drag, and hover agree by construction. `null` means nothing
    // selectable is under the cursor — clear (context-scoped: `additive` is
    // false inside a context, so an in-context miss deselects without exiting).
    // Set by the THIRD press of a click run on the Select tool (SketchUp's
    // triple-click "select all connected") and consumed by the very next
    // handleSelect — which, at the top level, is that press's own deferred
    // pointerup pick. A line or curve pick then widens to its whole
    // connected island; anything else is unaffected.
    let selectIslandOnPick = false
    function handleSelect(snap: Snap | null, ray: Ray): void {
      // Selection is scoped by `resolveSelectableRef`, so Shift-additive is
      // safe inside an editing context too. Component booleans require two
      // sibling definition members; disabling additive selection here made
      // that valid kernel operation unreachable from the real UI.
      const mode = selectModeRef.current
      let ref = resolveSelectableRef(snap, ray, selectionDeps())
      const widen = selectIslandOnPick
      selectIslandOnPick = false
      if (widen && ref !== null && isDraftRef(ref) && (ref.kind === 'draft-edge' || ref.kind === 'draft-curve')) {
        // A line or curve widens to the whole connected shape it belongs to
        // (triple-click: "select all connected"). A stale ref simply keeps
        // the narrow pick.
        const unit = resolveDraft(wasmScene, ref)?.unit
        if (unit !== undefined && unit !== null) ref = draftRef('draft-island', ref.ctx, unit.key)
      }
      // Snap BEFORE node, deliberately: a consumer keying inspection off
      // `onSelect` (Shop Mode's tap-to-inspect) stashes the snap in a ref
      // and reads it inside its `onSelect` handler — firing the snap
      // second would hand that handler the PREVIOUS tap's snap, an
      // off-by-one misreporting which edge/face was actually tapped.
      onSelectSnapRef.current?.(snap)
      onSelectRef.current?.(ref, mode)
      scheduleRender()
    }

    const toolController = new ToolController(wasmScene, handleSelect,
      (snap, ray) => resolveSelectableRef(snap, ray, selectionDeps()))
    toolControllerRef.current = toolController

    // Orbit/Pan/Zoom/Zoom Window are just OrbitControls `mouseButtons` remaps
    // (see the tool-switch below), not real Tool instances — so unlike every
    // geometry tool, none of them has an object to host a VCB buffer or a
    // meaningful `statusHint()`. `activeCameraTool` is the minimal state that
    // lets `reportToolHint` (just below) and Field of View typed entry (see
    // the "camera-mode tracking + FOV entry" section further down) work
    // anyway. Declared here (rather than down in that section) because
    // `reportToolHint` reads it synchronously on the very next line — this is
    // a `let`, not a hoisted `function`, so the read needs the declaration to
    // have already RUN, not just be hoisted.
    let activeCameraTool: 'Orbit' | 'Pan' | 'Zoom' | 'ZoomWindow' | null = null

    /** Eye height (meters) for Position Camera / Look Around / Walk
     * (docs/design/camera.md §4) — SESSION-shared across all three, VCB-
     * editable from any of them. A plain closure `let`, not per-tool state:
     * a fresh tool instance is constructed on every activation (the
     * `makeXTool()` convention this file already uses throughout), so the
     * value has to live above any single instance to actually persist. */
    let eyeHeightM = DEFAULT_EYE_HEIGHT_M

    // Live status-bar guidance: re-poll the active tool's stage hint after
    // every routed event (the wrapped listeners below) and on tool switches,
    // pushing CHANGES up — a string compare keeps the per-move cost trivial.
    let lastToolHint: string | null = null
    /** A reference edge is caught (`referenceEdge.ts`): the hint says so. */
    let referenceEdgeCaught = false
    /** Live window/crossing state of an active marquee drag, for the status bar. */
    let marqueeHint: 'window' | 'crossing' | null = null
    function withReferenceEdgeHint(hint: string | null): string | null {
      if (!referenceEdgeCaught) return hint
      const note = t`Snaps parallel to the magenta reference edge — rest on another edge for a second to replace it.`
      return hint === null ? note : `${hint} ${note}`
    }
    function reportToolHint(): void {
      // Camera tools (Orbit/Pan/Zoom/Zoom Window) park the controller on
      // Select — for Orbit/Pan/Zoom because OrbitControls owns the left
      // button (left-clicks navigate, they don't select); for Zoom Window
      // because it owns left-drag itself (see the Zoom Window section) —
      // either way Select's own hint would mislabel them. Report null and
      // let the status bar fall back to the camera tool's static
      // description. `activeCameraTool` (like `cameraModeRef`) is set
      // BEFORE resetToSelect() fires the tool-change listener, so this
      // reads the new mode.
      const hint = activeCameraTool !== null
        ? null
        : marqueeHint !== null && toolController.activeToolName === 'Select'
          ? (marqueeHint === 'crossing'
            ? t`Crossing selection: picks everything the box touches. Drag left to right for a window selection.`
            : t`Window selection: picks objects the box fully encloses or mostly covers. Drag right to left for a crossing selection.`)
          : withReferenceEdgeHint(toolController.activeTool.statusHint?.() ?? null)
      if (hint !== lastToolHint) {
        lastToolHint = hint
        onToolHintRef.current?.(hint)
      }
    }
    // ------------------------------------------------- reference edge
    // An edge the cursor rests on for a second during a gesture becomes the
    // one reference line the gesture snaps parallel to (`referenceEdge.ts`):
    // drawn in magenta until the gesture ends.
    const referenceEdgeGroup = new THREE.Group()
    referenceEdgeGroup.name = 'ReferenceEdge'
    threeScene.add(referenceEdgeGroup)
    function drawReferenceEdge(ref: ReferenceEdge | null): void {
      for (const child of referenceEdgeGroup.children) {
        if (child instanceof THREE.Line) {
          child.geometry.dispose()
          if (child.material instanceof THREE.Material) child.material.dispose()
        }
      }
      referenceEdgeGroup.clear()
      if (ref === null) return
      const geo = new THREE.BufferGeometry()
      geo.setAttribute('position', new THREE.BufferAttribute(new Float32Array([...ref.a, ...ref.b]), 3))
      const mat = new THREE.LineBasicMaterial({ color: REFERENCE_EDGE_COLOR, depthTest: false, transparent: true })
      const line = new THREE.LineSegments(geo, mat)
      line.renderOrder = 999
      referenceEdgeGroup.add(line)
    }
    const referenceEdge = new ReferenceEdgeTracker((ref) => {
      const tool = toolController.activeTool
      // A dwell that ends after its gesture did catches nothing.
      if (ref !== null && (tool.referenceEdgeGesture?.() ?? null) === null) {
        referenceEdge.clear()
        return
      }
      tool.setReferenceEdge?.(ref)
      drawReferenceEdge(ref)
      syncReferenceEdgeShown()
      // A cursor resting on the edge sends no event: snap again now.
      if (ref !== null) reresolveToolAtPointer()
      reportToolHint()
      scheduleRender()
    })
    /** Draw the reference, and name it in the hint, only while the gesture
     *  can snap to it. */
    function syncReferenceEdgeShown(): void {
      const shown = referenceEdge.shown(toolController.activeTool) !== null
      if (shown === referenceEdgeCaught) return
      referenceEdgeCaught = shown
      referenceEdgeGroup.visible = shown
      reportToolHint()
      scheduleRender()
    }
    /** The tool's snap with the reference edge applied: the edge under the
     *  cursor feeds the dwell, and a tool that offers an anchor (Move) gets
     *  the line through it along the reference. Outside a gesture the
     *  reference is dropped. */
    function withReferenceEdge(tool: Tool, snap: Snap | null, ray: Ray, viewportH: number): Snap | null {
      const gesture = tool.referenceEdgeGesture?.() ?? null
      if (gesture === null) {
        referenceEdge.clear()
        return snap
      }
      // A replay at the last canvas position is no rest on an edge.
      if (pointerInsideCanvas) referenceEdge.observe(snap, wasmScene, (dir) => gestureCanUse(tool, dir))
      syncReferenceEdgeShown()
      const ref = referenceEdge.current
      if (ref === null || gesture.anchor === undefined) return snap
      const tolerance = (p: V3): number =>
        rig.worldPerPixel(camera.position.distanceTo(new THREE.Vector3(p[0], p[1], p[2])), viewportH) * REFERENCE_EDGE_SNAP_PX
      return parallelSnap(ref, gesture.anchor, ray, snap, tolerance, gesture.planeNormal) ?? snap
    }

    toolController.onToolChange(() => {
      referenceEdge.clear()
      reportToolHint()
      refreshAcquireHover()
    })
    reportToolHint()
    reportToolHintRef.current = reportToolHint

    // ------------------------------------------------- select-all + marquee
    /**
     * Top-level selectable candidates with their visible leaf geometry ids.
     * Nodes whose every leaf is hidden (manually or via tags) are skipped —
     * neither Select All nor a marquee should sweep up invisible geometry.
     */
    /** Expand a node to its non-hidden leaf ids; null when every leaf is
     * hidden (the node has nothing on screen to select). */
    function visibleLeaves(node: NodeRef): { leafObjects: bigint[]; leafInstances: bigint[] } | null {
      const getGroupMembers = (gid: bigint): NodeRef[] =>
        wasmScene.group_members(gid).map(nodeRefFromJs)
      const { objectIds, instanceIds } = collectLeafIds(node, getGroupMembers)
      const leafObjects = objectIds.filter((id) => !hiddenObjectIdsRef.current.has(id))
      const leafInstances = instanceIds.filter((id) => !hiddenInstanceIdsRef.current.has(id))
      if (leafObjects.length === 0 && leafInstances.length === 0) return null
      return { leafObjects, leafInstances }
    }

    function visibleTopLevelCandidates(): {
      node: NodeRef
      leafObjects: bigint[]
      leafInstances: bigint[]
    }[] {
      // While a session is open, Select All / marquee scope to exactly the
      // innermost frame's own scope — outside geometry must not be
      // marquee-selectable. Session-scoped nodes are always genuinely
      // top-level (a component session's members are baked to world
      // objects; a group session's are surfaced by the ungroup posture), so
      // this is a flat nodeKey-membership check against `top_level_nodes()`,
      // not a tree walk — and, unlike the old object-only check, now admits
      // group/instance direct members too (a group session's members can be
      // any node kind).
      const sessionScope = sessionScopeKeysRef.current
      const out: { node: NodeRef; leafObjects: bigint[]; leafInstances: bigint[] }[] = []
      for (const nj of wasmScene.top_level_nodes()) {
        const node = nodeRefFromJs(nj)
        if (sessionScope != null && !sessionScope.has(nodeKey(node))) continue
        const leaves = visibleLeaves(node)
        if (leaves === null) continue
        out.push({ node, ...leaves })
      }
      return out
    }

    /** Free-standing sketch refs (the kernel lists visible sketches only).
     *
     * Known scoping gap: unlike `visibleTopLevelCandidates`, this is NOT
     * filtered to an open COMPONENT session's own geometry via
     * `explode_session_sketches()` — the sketch analog of the object
     * scoping above, so a pre-existing, unrelated top-level sketch is not
     * selectable while a component session is open (a sketch drawn during
     * the session IS in the set: its creation attributes to the session,
     * and a fold-in extrude is meant to reach it). A GROUP session
     * deliberately does NOT restrict sketches at all — world sketches are
     * global (docs/design/group-session.md) — which this gets for free:
     * `explode_session_sketches()` answers `undefined` (no scoping) unless
     * the INNERMOST frame is specifically a component session. */
    function visibleSketchRefs(): NodeRef[] {
      const sessionSketches = wasmScene.explode_session_sketches()
      const inScope =
        sessionSketches === undefined ? null : new Set(Array.from(sessionSketches))
      // One ref per drawn shape that has an edge in an in-scope free sketch:
      // the plane of each sketch is listed once, its shapes deduplicated.
      const out: NodeRef[] = []
      const seenCtx = new Set<string>()
      for (const sid of Array.from(wasmScene.sketch_ids())) {
        if (inScope !== null && !inScope.has(sid)) continue
        const ctx = ctxOfSketchUnits(wasmScene, sid)
        if (ctx === null || seenCtx.has(ctx)) continue
        seenCtx.add(ctx)
        const pu = readPlaneUnits(wasmScene, ctx)
        if (pu === null) continue
        for (const unit of pu.units) {
          const hasFree = unit.edges.some(
            (e) => e.store.kind === 'free' && (inScope === null || inScope.has(e.store.sketch)),
          )
          if (hasFree) out.push(draftRef('draft-island', ctx, unit.key))
        }
      }
      return out
    }

    /** One ref per drawn shape lying on a visible object's drawing planes —
     *  drawing on a face (and an object's owned sketches), found through
     *  `object_drawing_planes` and listed on the shared plane context, so the
     *  refs equal what a click on the same drawing selects. Definition
     *  members are posed through their instance. */
    function visibleObjectDrawingRefs(): NodeRef[] {
      const out: NodeRef[] = []
      const seen = new Set<string>()
      const collect = (objects: readonly bigint[], instance: bigint | null, pose: ArrayLike<number> | null): void =>
        objectDrawingIslands(wasmScene, objects, instance, pose, seen, out)
      for (const cand of visibleTopLevelCandidates()) {
        collect(cand.leafObjects, null, null)
        for (const inst of cand.leafInstances) {
          const def = wasmScene.instance_def(inst)
          const pose = wasmScene.instance_pose(inst)
          if (def === undefined || pose === undefined) continue
          collect(Array.from(wasmScene.component_member_objects(def)), inst, pose)
        }
      }
      return out
    }

    /** What a click can select inside an open instance or single-solid
     *  context (empty for the top level and for a group). */
    function contextClickableRefs(): NodeRef[] {
      const found = contextSelectableRefs(
        wasmScene as never,
        activeContextRef.current,
        (o, i) => isPickHidden(hiddenObjectIdsRef.current, hiddenInstanceIdsRef.current, o, i),
      )
      return found === null ? [] : dedupeRefs([...found.objects, ...found.drawn])
    }

    /**
     * Select All (Edit ▸ Select All / ⌘A). At the top level: every visible
     * top-level node plus every free-standing sketch island plus every drawn
     * shape on a visible solid's faces (one island each, as on the ground). Inside a group's
     * editing context: the group's direct members (what clicks select
     * there). Inside an instance/object context there is no multi-selectable
     * child set yet — no-op.
     */
    function selectAll(): void {
      const ctx = activeContextRef.current
      if (ctx.length > 0) {
        const top = ctx[ctx.length - 1]
        if (top.kind !== 'group') {
          // An instance or a single solid: what a click can select there.
          const refs = contextClickableRefs()
          if (refs.length > 0) {
            onSelectManyRef.current?.(refs, 'replace')
            scheduleRender()
          } else {
            onToastRef.current?.(t`Nothing here to select. Double-click empty space to leave this context.`)
          }
          return
        }
        // Same visibility rule as the top level: hidden members stay out.
        const members = wasmScene.group_members(top.id)
          .map(nodeRefFromJs)
          .filter((m) => visibleLeaves(m) !== null)
        if (members.length > 0) {
          onSelectManyRef.current?.(members, 'replace')
          scheduleRender()
        }
        return
      }
      const refs: SelItem[] = dedupeRefs([...visibleTopLevelCandidates().map((c) => c.node), ...visibleSketchRefs(), ...visibleObjectDrawingRefs()])
      if (atModelLevel()) refs.push(...shownGuidesAndAnnotations())
      if (refs.length > 0) {
        onSelectManyRef.current?.(refs, 'replace')
        scheduleRender()
      }
    }

    /** Whether no editing context or session is open: the level where the
     *  document's construction guides and annotations live, so the level
     *  Select All and Invert Selection take them at. */
    function atModelLevel(): boolean {
      return activeContextRef.current.length === 0 && sessionStackRef.current.length === 0
    }

    /** Every guide and annotation on screen: the guides while View ▸ Guides
     *  is on, and in either case none on a hidden tag. */
    function shownGuidesAndAnnotations(): SelItem[] {
      const out: SelItem[] = []
      if (sceneRenderer.guidesGroup.visible) {
        for (const id of wasmScene.guide_ids()) out.push({ kind: 'guide', id })
      }
      for (const id of shownAnnotationIds(wasmScene)) out.push({ kind: 'annotation', id })
      return out
    }

    /**
     * Invert Selection (Edit ▸ Invert Selection): the complement of the
     * current selection within exactly the set Select All would pick at this
     * level — visible top-level nodes + drawn islands (free or on faces), or an open
     * group session's visible direct members. Sub-entity selections
     * (a line, a curve) have no per-edge complement in that set, so the
     * island that owns a selected line/curve counts as selected and stays
     * out — inverting "one segment of an L" yields everything except the L,
     * never the L minus its segment. Replaces the selection (an inverted
     * full selection is empty).
     */
    function invertSelection(): void {
      const ctx = activeContextRef.current
      let candidates: NodeRef[]
      if (ctx.length > 0) {
        const top = ctx[ctx.length - 1]
        if (top.kind !== 'group') {
          candidates = contextClickableRefs()
          if (candidates.length === 0) {
            onToastRef.current?.(t`Nothing here to select. Double-click empty space to leave this context.`)
            return
          }
        } else {
          candidates = wasmScene.group_members(top.id)
            .map(nodeRefFromJs)
            .filter((m) => visibleLeaves(m) !== null)
        }
      } else {
        // Inside an open group session the group's own members are the whole
        // universe to invert within — free sketches are world-global there
        // (drawing inside a group targets world sketches by design), but
        // "everything except what I picked" inside a group must not reach
        // out to shapes drawn beside it. A component session keeps its own
        // scoped sketches (`visibleSketchRefs` already filters those).
        const innermost = sessionStackRef.current[sessionStackRef.current.length - 1]
        const sketches = innermost !== undefined && innermost.kind === 'group' ? [] : [...visibleSketchRefs(), ...visibleObjectDrawingRefs()]
        candidates = [...visibleTopLevelCandidates().map((c) => c.node), ...sketches]
      }
      const refs: SelItem[] = invertWithin(wasmScene, candidates, selectedIdsRef.current)
      if (atModelLevel()) {
        const selected = new Set([
          ...selectedGuidesRef.current.map((id) => selKey({ kind: 'guide', id })),
          ...selectedAnnotationsRef.current.map((id) => selKey({ kind: 'annotation', id })),
        ])
        refs.push(...shownGuidesAndAnnotations().filter((s) => !selected.has(selKey(s))))
      }
      onSelectManyRef.current?.(refs, 'replace')
      scheduleRender()
    }

    /** One face mesh's worth of hit-test geometry. */
    interface MarqueePart {
      positions: ArrayLike<number>
      index: ArrayLike<number> | null
      matrixWorld: THREE.Matrix4
      /** Local-space bounds of `positions` (cached per buffer). */
      box: THREE.Box3
    }
    const partBoxes = new WeakMap<object, THREE.Box3>()
    function boxOfPositions(positions: ArrayLike<number>): THREE.Box3 {
      let box = partBoxes.get(positions)
      if (box === undefined) {
        box = new THREE.Box3().setFromArray(positions as ArrayLike<number> as number[])
        partBoxes.set(positions, box)
      }
      return box
    }

    /** The face geometry rendered for one node's visible leaves. Instances
     * are read from the renderer's member cache, never materialized. */
    function candidateParts(cand: { leafObjects: bigint[]; leafInstances: bigint[]; member?: { instance: bigint; object: bigint } }): MarqueePart[] {
      const parts: MarqueePart[] = []
      if (cand.member !== undefined) {
        for (const p of sceneRenderer.instanceFaceParts(cand.member.instance, cand.member.object) ?? []) {
          parts.push({ positions: p.positions, index: p.indices, matrixWorld: p.matrixWorld, box: boxOfPositions(p.positions) })
        }
        return parts
      }
      for (const id of cand.leafObjects) {
        sceneRenderer.getObjectGroup(id)?.traverse((child) => {
          if (!(child instanceof THREE.Mesh)) return
          const positions = child.geometry.getAttribute('position').array
          parts.push({
            positions,
            index: child.geometry.index?.array ?? null,
            matrixWorld: child.matrixWorld,
            box: boxOfPositions(positions),
          })
        })
      }
      for (const id of cand.leafInstances) {
        for (const p of sceneRenderer.instanceFaceParts(id) ?? []) {
          parts.push({ positions: p.positions, index: p.indices, matrixWorld: p.matrixWorld, box: boxOfPositions(p.positions) })
        }
      }
      return parts
    }

    /** World endpoints (xyz pairs) of the lines drawn inside each of the
     *  leaf instances: the kernel's one walk of what a placement draws
     *  (`instance_sketch_placements`, nested definitions and loans included),
     *  each sketch through `instance_pose × its placement pose`. A lines-only
     *  instance has no face part but is drawn all the same, so a marquee must
     *  be able to reach it. */
    function instanceDrawnSegments(instances: readonly bigint[]): number[] {
      const out: number[] = []
      for (const id of instances) {
        const instancePose = wasmScene.instance_pose(id)
        if (instancePose === undefined) continue
        const placements = wasmScene.instance_sketch_placements(id)
        try {
          if (placements.is_empty()) continue
          const sketches = placements.sketches()
          const poses = placements.poses()
          for (let k = 0; k < sketches.length; k++) {
            const toWorld = composeAffine(
              Array.from(poses.subarray(k * 12, k * 12 + 12)) as unknown as Affine,
              Array.from(instancePose) as unknown as Affine,
            )
            const lines = wasmScene.sketch_lines(sketches[k])
            for (let i = 0; i + 2 < lines.length; i += 3) {
              out.push(...applyAffineToPoint(toWorld, [lines[i], lines[i + 1], lines[i + 2]]))
            }
          }
        } finally {
          placements.free()
        }
      }
      return out
    }

    /**
     * The nodes a completed marquee selects. Window mode (L→R) requires every
     * vertex of every visible leaf mesh inside the rect; crossing mode (R→L)
     * takes any triangle/segment touching it. Construction guides keep their
     * own click-selection path and are not swept up.
     */
    /** The solids a marquee can sweep at the current depth: the top level's
     *  nodes, a group's direct members, or an instance's definition members
     *  (tested in the instance pose). A single solid has none. */
    function marqueeCandidates(): { node: NodeRef; leafObjects: bigint[]; leafInstances: bigint[]; member?: { instance: bigint; object: bigint } }[] {
      const ctx = activeContextRef.current
      if (ctx.length === 0) return visibleTopLevelCandidates()
      const top = ctx[ctx.length - 1]
      if (top.kind === 'group') {
        const out: { node: NodeRef; leafObjects: bigint[]; leafInstances: bigint[] }[] = []
        for (const m of wasmScene.group_members(top.id).map(nodeRefFromJs)) {
          const leaves = visibleLeaves(m)
          if (leaves !== null) out.push({ node: m, ...leaves })
        }
        return out
      }
      if (top.kind === 'instance') {
        return contextClickableObjects().map((node) => ({
          node, leafObjects: [], leafInstances: [], member: { instance: top.id, object: node.id },
        }))
      }
      return []
    }

    function contextClickableObjects(): { kind: 'object'; id: bigint }[] {
      const found = contextSelectableRefs(
        wasmScene as never,
        activeContextRef.current,
        (o, i) => isPickHidden(hiddenObjectIdsRef.current, hiddenInstanceIdsRef.current, o, i),
      )
      return (found?.objects ?? []).filter((r): r is { kind: 'object'; id: bigint } => r.kind === 'object')
    }

    function computeMarqueeSelection(rect: MarqueeRect, mode: MarqueeMode): SelItem[] {
      // Matrices are current from the last render; a non-forced update only
      // touches nodes still flagged dirty.
      threeScene.updateMatrixWorld()
      const projector = new MarqueeProjector(camera, el.clientWidth, el.clientHeight)
      const out: SelItem[] = []

      const bb: ScreenBounds = { minX: 0, minY: 0, maxX: 0, maxY: 0 }
      const identity = new THREE.Matrix4()
      const scratchPoint = new THREE.Vector3()
      for (const cand of marqueeCandidates()) {
        const parts = candidateParts(cand)
        // The lines drawn inside the candidate's instances count as drawn
        // parts of it (a member pick in an instance context has none).
        const lines = cand.member === undefined ? instanceDrawnSegments(cand.leafInstances) : []
        if (parts.length === 0 && lines.length === 0) continue
        // Cheap per-part screen bounds from the local bounding box (null when
        // a corner is behind the camera). A large group is thousands of
        // parts; most are nowhere near the rect and must not cost a vertex
        // scan.
        const bounds: (ScreenBounds | null)[] = parts.map((pt) =>
          projector.boxScreenBounds(pt.box, pt.matrixWorld, bb) ? { ...bb } : null,
        )
        const touches = (i: number): boolean => {
          const b = bounds[i]
          if (b !== null && (b.maxX < rect.minX || b.minX > rect.maxX || b.maxY < rect.minY || b.minY > rect.maxY)) {
            return false
          }
          return projector.meshTouchesRect(parts[i].positions, parts[i].index, parts[i].matrixWorld, rect)
        }
        const linesInside = lines.length === 0 || projector.allVerticesInRect(lines, identity, rect)
        const linesTouch = (): boolean => lines.length > 0 && projector.segmentsTouchRect(lines, identity, rect)
        let hit = false
        if (mode === 'window') {
          hit = linesInside && parts.every((pt, i) => {
            // Box inside the rect proves every vertex is; a box that pokes out
            // (rotated geometry overshoots its corners) still needs the scan.
            const b = bounds[i]
            if (b !== null && b.minX >= rect.minX && b.maxX <= rect.maxX && b.minY >= rect.minY && b.maxY <= rect.maxY) return true
            return projector.allVerticesInRect(pt.positions, pt.matrixWorld, rect)
          })
          if (!hit) {
            // Not fully enclosed: still picked when the window swallows most
            // of the object (WINDOW_COVERAGE_MIN of its on-screen extent),
            // lines drawn inside it counted as parts of it. The exact extents
            // are only worth scanning when the rect reaches the object's box
            // at all; a part whose box corner is behind the camera has no box
            // bounds and goes straight to the exact scan. A lines-only
            // instance gets the same rule, but one with no screen area (a
            // single line, collinear lines, seen edge-on: tested on the
            // projected points, not the axis-aligned rect, which a diagonal
            // line fills) only ever matches by full enclosure.
            const flat = parts.length === 0 && projector.isScreenCollinear(lines, identity)
            let reaches = !flat
            if (reaches && bounds.every((b) => b !== null)) {
              const u = emptyScreenBounds()
              for (const b of bounds) {
                u.minX = Math.min(u.minX, b!.minX); u.maxX = Math.max(u.maxX, b!.maxX)
                u.minY = Math.min(u.minY, b!.minY); u.maxY = Math.max(u.maxY, b!.maxY)
              }
              // The lines' own box joins the cull box, so an instance with
              // lines still skips the exact scan when the rect misses both.
              if (lines.length > 0) {
                const lineBox = new THREE.Box3()
                for (let i = 0; i + 2 < lines.length; i += 3) {
                  lineBox.expandByPoint(scratchPoint.set(lines[i], lines[i + 1], lines[i + 2]))
                }
                if (projector.boxScreenBounds(lineBox, identity, bb)) {
                  u.minX = Math.min(u.minX, bb.minX); u.maxX = Math.max(u.maxX, bb.maxX)
                  u.minY = Math.min(u.minY, bb.minY); u.maxY = Math.max(u.maxY, bb.maxY)
                  reaches = boundsCoverage(u, rect) > 0
                } else {
                  reaches = true
                }
              } else {
                reaches = boundsCoverage(u, rect) > 0
              }
            }
            if (reaches) {
              const acc = emptyScreenBounds()
              const allFront = parts.every((pt) => projector.extendScreenBounds(pt.positions, pt.matrixWorld, acc)) &&
                (lines.length === 0 || projector.extendScreenBounds(lines, identity, acc))
              // The window must also touch the object itself: a ring or frame
              // can have most of its bounding box empty, and a window drawn
              // inside the hole is not aimed at it.
              hit = allFront && boundsCoverage(acc, rect) >= WINDOW_COVERAGE_MIN &&
                (parts.some((_, i) => touches(i)) || linesTouch())
            }
          }
        } else {
          hit = parts.some((_, i) => touches(i)) || linesTouch()
        }
        if (hit) out.push(cand.node)
      }

      const drawn = marqueeDrawnRefs(
        wasmScene as never,
        activeContextRef.current,
        (o, i) => isPickHidden(hiddenObjectIdsRef.current, hiddenInstanceIdsRef.current, o, i),
        () => [...visibleSketchRefs(), ...visibleObjectDrawingRefs()],
      )
      const drawnSeen = new Set<string>()
      for (const s of drawn) {
        if (drawnSeen.has(nodeKey(s))) continue
        drawnSeen.add(nodeKey(s))
        const lines = geometryOf(wasmScene, s)
        if (lines.length === 0) continue
        const hit = mode === 'window'
          ? projector.allVerticesInRect(lines, identity, rect)
          : projector.segmentsTouchRect(lines, identity, rect)
        if (hit) out.push(s)
      }
      out.push(...marqueeGuidesAndAnnotations(projector, rect, mode))
      return out
    }

    /**
     * The shown guides and annotations a marquee takes, by the rules a drawn
     * line follows: under a window when the rect holds the whole of it, under
     * a crossing when it touches the rect. A point guide is its point, an
     * annotation the line a click on it picks (`annotationPickSegment`). A
     * line guide that runs on without end can never sit whole inside a
     * window, so only a crossing takes it; one bounded at both ends is a
     * segment like any other.
     */
    function marqueeGuidesAndAnnotations(projector: MarqueeProjector, rect: MarqueeRect, mode: MarqueeMode): SelItem[] {
      const out: SelItem[] = []
      const identity = new THREE.Matrix4()
      const takes = (positions: number[]): boolean =>
        mode === 'window'
          ? projector.allVerticesInRect(positions, identity, rect)
          : projector.segmentsTouchRect(positions, identity, rect)
      if (sceneRenderer.guidesGroup.visible) {
        const eye = camera.position
        for (const id of wasmScene.guide_ids()) {
          const kind = wasmScene.guide_kind(id)
          const g = wasmScene.guide_geometry(id)
          if (kind === undefined || g === undefined) continue
          let hit = false
          if (kind === 'point') {
            hit = projector.allVerticesInRect([g[0], g[1], g[2]], identity, rect)
          } else if (kind === 'line') {
            const len = Math.hypot(g[3], g[4], g[5])
            if (len < 1e-9) continue
            const ux = g[3] / len, uy = g[4] / len, uz = g[5] / len
            const { lo, hi } = guideSpanOf(g)
            if (mode === 'window' && !(Number.isFinite(lo) && Number.isFinite(hi))) continue
            // An open end runs on past anything the camera shows: out to the
            // far plane either side of the point nearest the eye.
            const near = (eye.x - g[0]) * ux + (eye.y - g[1]) * uy + (eye.z - g[2]) * uz
            const t0 = Number.isFinite(lo) ? lo : near - camera.far
            const t1 = Number.isFinite(hi) ? hi : near + camera.far
            if (t0 >= t1) continue
            hit = takes([g[0] + ux * t0, g[1] + uy * t0, g[2] + uz * t0, g[0] + ux * t1, g[1] + uy * t1, g[2] + uz * t1])
          }
          if (hit) out.push({ kind: 'guide', id })
        }
      }
      for (const id of shownAnnotationIds(wasmScene)) {
        const seg = annotationPickSegment(id)
        if (seg !== null && takes([...seg[0], ...seg[1]])) out.push({ kind: 'annotation', id })
      }
      return out
    }

    /**
     * The Select tool's click-pick chain — a construction guide first (thin
     * deliberate targets beat the object beneath), then the tool's ray-pick
     * fallback chain. Shared by the in-context immediate press and the
     * top-level deferred (pointerup) click so the two paths stay in lockstep.
     *
     * `readOnly` (shop-mode playtest finding 5) passes `1` as the aperture
     * override — the unscaled, mouse-tuned acquire radius rather than the
     * coarse-pointer-widened one every other tool keeps (SnapService.resolve's
     * `apertureScaleOverride` doc has the empirical case: a scattered
     * face-tap sweep against a 1m fixture cube found the doubled radius
     * resolving 'edge' for 5 of 7 taps comfortably inside the face's own
     * silhouette). Shop Mode's tap-to-inspect is the only caller this
     * affects — Tape Measure's own hover/commit resolution (this file's
     * other `snapService.resolve` call sites) keeps the full widening,
     * since it genuinely needs it to acquire thin targets on a phone.
     */
    /**
     * Shop Mode round-3 playtest finding 2: Shop Mode renders no world axes
     * at all (`showAxes=false`), so an `'on-axis'` snap is a target the
     * Select tap-pick can resolve to that references nothing on screen —
     * excluded outright, `readOnly` only, and ONLY for the Select tap chain
     * (this function's own callers, plus the general hover path when Select
     * is active, gated the same way below). `classifySnapPick` already
     * treats an axis snap as non-selectable (`kind: 'fallback'`) for the
     * SELECTED node itself, so this changes only what a hover/tap cue can
     * show (SnapDot, tooltip, status text) — never what a tap can select,
     * and never anything for the editor (`readOnlyRef.current` gates it) or
     * for Tape Measure (which needs the full on-axis snap — see
     * `CueLayer.update`'s own `suppressAxisLine` flag for that tool's
     * narrower exclusion, the rendered guide LINE only).
     */
    function excludeAxisSnapForSelect(snap: Snap | null): Snap | null {
      if (!readOnlyRef.current) return snap
      return snap?.kind === 'on-axis' ? null : snap
    }

    /** Whether a LINE (not a fill) drawn inside a component is what a click
     *  at `ray` would take: like a free line, it beats a guide lying along it. */
    function componentLineUnder(ray: Ray): boolean {
      return instanceSketchUnderRay(ray, selectionDeps())?.via === 'edge'
    }

    /** The snap a Select click resolves under `ray`: the one its
     *  `resolveSelectableRef` reads. */
    function selectClickSnap(ray: Ray): Snap | null {
      const { snap: rawSnap } = snapService.resolve(
        ray, el.clientHeight, apertureBasis(),
        undefined, undefined, undefined, undefined, undefined,
        readOnlyRef.current ? 1 : undefined,
        undefined, true,
      )
      return excludeAxisSnapForSelect(rawSnap)
    }

    /** The guide a Select click at (`ndcX`, `ndcY`) takes, or null. A drawn
     *  line under the cursor, on a face or on the ground, wins over a guide
     *  lying along it: guides are often placed exactly on the edges a shape
     *  was drawn to, and the line is what the click is for. The guide stays
     *  selectable anywhere else along its length. */
    function selectClickGuide(ndcX: number, ndcY: number, ray: Ray, snap: Snap | null): bigint | null {
      const g = pickGuide(ndcX, ndcY)
      if (g === null) return null
      const under = resolveSelectableRef(snap, ray, selectionDeps())
      const lineUnder = (under !== null && (under.kind === 'draft-edge' || under.kind === 'draft-curve')) ||
        componentLineUnder(ray)
      return lineUnder ? null : g
    }

    function dispatchSelectPick(ndcX: number, ndcY: number, ray: Ray): void {
      // An annotation under a modified click joins or leaves the selection;
      // a plain press on one already selected it (and armed its drag) in
      // onPointerDown. Shop Mode picks no annotations at all.
      if (!readOnlyRef.current) {
        const annotationId = pickAnnotation(ndcX, ndcY)
        if (annotationId !== null) {
          onSelectAnnotationRef.current?.(annotationId, selectModeRef.current)
          scheduleRender()
          return
        }
      }
      const snap = selectClickSnap(ray)
      const g = selectClickGuide(ndcX, ndcY, ray, snap)
      if (g !== null) {
        onSelectGuideRef.current?.(g, selectModeRef.current)
        scheduleRender()
        return
      }
      toolController.activeTool.onPointerDown(snap, ray)
    }

    /**
     * What a Select click at (`ndcX`, `ndcY`), along `ray`, takes, in the
     * order `dispatchSelectPick` tries: an annotation, then a guide (unless
     * a drawn line along it wins), then the selectable node under the snap.
     * With `withEdge`, `viaEdge` says a solid was taken through one of its
     * sharp edges rather than a face (`onSolidEdge`), as an Eraser stroke
     * asks; it is false otherwise. The Eraser's click and its hover
     * highlight (`ClickAcquire.select`) both run it, so the highlight never
     * differs from what the click takes. Without `withEdge` the answer is
     * kept until the current task ends (`clickPickMemo`).
     */
    function selectClickItem(ndcX: number, ndcY: number, ray: Ray, withEdge = false): { item: SelItem; viaEdge: boolean } | null {
      if (withEdge) return selectClickItemNow(ndcX, ndcY, ray, true)
      const memo = clickPickMemo
      if (memo !== null && Math.abs(memo.ndcX - ndcX) < SAME_NDC && Math.abs(memo.ndcY - ndcY) < SAME_NDC) return memo.hit
      const hit = selectClickItemNow(ndcX, ndcY, ray, false)
      if (clickPickMemo === null) queueMicrotask(() => { clickPickMemo = null })
      clickPickMemo = { ndcX, ndcY, hit }
      return hit
    }

    /**
     * The last `selectClickItem` answer without the edge test, kept until
     * the current task ends. One pointer move asks it twice at the same
     * pixel, for the hover highlight (`refreshAcquireHover`) and for the
     * Eraser's own target (`selectClickAt`), and nothing in that one task
     * changes the scene or the camera between the two.
     */
    let clickPickMemo: { ndcX: number; ndcY: number; hit: { item: SelItem; viaEdge: boolean } | null } | null = null
    /** Two NDC this close are the same pixel, measured two ways. */
    const SAME_NDC = 1e-6

    /** `selectClickItem`, always picked afresh. */
    function selectClickItemNow(ndcX: number, ndcY: number, ray: Ray, withEdge: boolean): { item: SelItem; viaEdge: boolean } | null {
      if (!readOnlyRef.current) {
        const annotation = pickAnnotation(ndcX, ndcY)
        if (annotation !== null) return { item: { kind: 'annotation', id: annotation }, viaEdge: false }
      }
      // Each pick is a question of its own, with no hysteresis: a point held
      // by an earlier query (the last stroke sample, or the per-move snap)
      // must not answer for a pixel up to the release radius away from it.
      // The Eraser shows no inference, so the hold costs it nothing.
      snapService.clearHold()
      const snap = selectClickSnap(ray)
      const guide = selectClickGuide(ndcX, ndcY, ray, snap)
      if (guide !== null) return { item: { kind: 'guide', id: guide }, viaEdge: false }
      const ref = resolveSelectableRef(snap, ray, selectionDeps())
      if (ref === null) return null
      const solid = ref.kind === 'object' || ref.kind === 'group' || ref.kind === 'instance'
      return { item: ref, viaEdge: withEdge && solid && onSolidEdge(snap, ray) }
    }

    /** How far beside a point snap `onSolidEdge` also aims, in CSS pixels. */
    const POINT_AIM_NUDGE_PX = 2

    /**
     * Whether a pick along `ray`, resolved to `snap`, is on a sharp edge of
     * a solid. The snap alone is not enough: a named point outranks the edge
     * it lies on, and along a curved rim the vertices are a few pixels
     * apart, so most of the rim snaps to a corner or a circle's quadrant.
     * So the face under the cursor is asked for a sharp edge of its own
     * within the snap radius; and a point snap that lies just off the
     * solid, where the ray meets no face, is asked again along a ray aimed
     * at the point. Lines drawn on a face are edges that bend nowhere, so
     * neither question ever answers with one of them. A solid with no
     * sharp edge at all (a sphere, a torus) is crossed along its outline
     * instead, which the stroke finds itself (`solidUnderRay`).
     */
    function onSolidEdge(snap: Snap | null, ray: Ray): boolean {
      if (snapOnSharpEdge(snap)) return true
      if (sharpEdgeNear(ray, snap)) return true
      if (snap === null || snap.object === undefined) return false
      return snap.elementKind !== 'edge' && pointNearSharpEdge(snap, ray)
    }

    /** Whether a ray aimed at point `snap`, from `ray`'s origin, finds a
     *  sharp edge (`sharpEdgeNear`). A point on the solid's outline is
     *  grazed by a ray aimed right at it, so the ray is also aimed a couple
     *  of pixels to each side. */
    function pointNearSharpEdge(snap: Snap, ray: Ray): boolean {
      const point = new THREE.Vector3(snap.x, snap.y, snap.z)
      const nudge = POINT_AIM_NUDGE_PX * rig.worldPerPixel(camera.position.distanceTo(point), el.clientHeight)
      const right = new THREE.Vector3(1, 0, 0).applyQuaternion(camera.quaternion).multiplyScalar(nudge)
      const up = new THREE.Vector3(0, 1, 0).applyQuaternion(camera.quaternion).multiplyScalar(nudge)
      const origin = new THREE.Vector3(...ray.origin)
      const zero = new THREE.Vector3()
      for (const [off, sign] of [[zero, 1], [right, 1], [right, -1], [up, 1], [up, -1]] as const) {
        const d = point.clone().addScaledVector(off, sign).sub(origin)
        const len = d.length()
        if (len === 0) continue
        if (sharpEdgeNear({ origin: ray.origin, direction: [d.x / len, d.y / len, d.z / len] }, snap)) return true
      }
      return false
    }

    /** Whether the face `ray` meets first has a sharp edge within the snap
     *  radius of the hit, on the Object (and instance) `snap` names when it
     *  names one (`pick_solid_edge`, the Fillet's edge pick). */
    function sharpEdgeNear(ray: Ray, snap: Snap | null): boolean {
      try {
        const [ox, oy, oz] = ray.origin
        const [dx, dy, dz] = ray.direction
        const fp = wasmScene.pick_face(ox, oy, oz, dx, dy, dz)
        if (fp === undefined) return false
        let depth: number
        try {
          depth = fp.depth()
        } finally {
          fp.free()
        }
        const dl = Math.hypot(dx, dy, dz) || 1
        const hit = new THREE.Vector3(ox + (dx / dl) * depth, oy + (dy / dl) * depth, oz + (dz / dl) * depth)
        const aperture = SNAP_RADIUS_PX * rig.worldPerPixel(camera.position.distanceTo(hit), el.clientHeight)
        const ep = wasmScene.pick_solid_edge(ox, oy, oz, dx, dy, dz, aperture)
        if (ep === undefined) return false
        try {
          if (ep.smooth()) return false
          if (snap === null || snap.object === undefined) return true
          return ep.object() === snap.object && ep.instance() === snap.instance
        } finally {
          ep.free()
        }
      } catch {
        return false
      }
    }

    /** Whether `snap` lies on an edge where a solid's faces meet at an
     *  angle: its logical edge is not empty. A line drawn on a face is an
     *  edge of the solid too, but one that bends nowhere, and the snap can
     *  catch it beside the line, where the pick takes the solid. */
    function snapOnSharpEdge(snap: Snap | null): boolean {
      if (snap === null || snap.elementKind !== 'edge' || snap.object === undefined || snap.element === undefined) return false
      try {
        const chain = wasmScene.logical_edge(snap.object, snap.element, false)
        try {
          return chain.edges().length > 0
        } finally {
          chain.free()
        }
      } catch {
        return false
      }
    }

    /** The NDC and world ray of canvas pixel (`xPx`, `yPx`), for the camera
     *  as it is now; null while the canvas has no size. */
    function canvasPixelRay(xPx: number, yPx: number): { ndcX: number; ndcY: number; ray: Ray } | null {
      // The same box `canvasPoint` measured the pixel in, as `pointerToNDC`
      // reads it, so a border or a CSS zoom moves neither.
      const rect = renderer.domElement.getBoundingClientRect()
      if (rect.width === 0 || rect.height === 0) return null
      const ndcX = (xPx / rect.width) * 2 - 1
      const ndcY = -((yPx / rect.height) * 2 - 1)
      camera.updateMatrixWorld()
      return { ndcX, ndcY, ray: makeWorldRay(ndcX, ndcY, camera) }
    }

    /** The snap a pointer at canvas pixel (`xPx`, `yPx`) would get, with no
     *  hold carried from a neighboring pixel: a tool sampling along a drag. */
    function snapAtPixel(xPx: number, yPx: number): { snap: Snap | null; ray: Ray } | null {
      const at = canvasPixelRay(xPx, yPx)
      if (at === null) return null
      const { snap } = snapService.resolveUnheld(at.ray, el.clientHeight, apertureBasis())
      return { snap, ray: at.ray }
    }

    /** `selectClickItem` at canvas pixel (`xPx`, `yPx`): what a Select click there takes. */
    function selectClickAt(xPx: number, yPx: number): SelItem | null {
      const at = canvasPixelRay(xPx, yPx)
      return at === null ? null : (selectClickItem(at.ndcX, at.ndcY, at.ray)?.item ?? null)
    }

    /** One sample of an Eraser stroke at canvas pixel (`xPx`, `yPx`): what a
     *  Select click there takes, whether a solid was taken through an edge,
     *  and the solid the ray meets first (`solidUnderRay`). */
    function strokeSampleAt(xPx: number, yPx: number): StrokeSample {
      const at = canvasPixelRay(xPx, yPx)
      if (at === null) return { pick: null, solid: null }
      return { pick: selectClickItem(at.ndcX, at.ndcY, at.ray, true), solid: solidUnderRay(at.ray) }
    }

    /** The solid face `ray` meets first: which Object (through which
     *  instance) it belongs to, where along the ray, and the node a Select
     *  click there takes (null outside the editing context). Lines drawn
     *  on the face do not hide it, so two stroke samples on different
     *  solids, or one on a solid and one off it, have crossed an outline. */
    function solidUnderRay(ray: Ray): StrokeSolid | null {
      try {
        const [ox, oy, oz] = ray.origin
        const [dx, dy, dz] = ray.direction
        const fp = wasmScene.pick_face(ox, oy, oz, dx, dy, dz)
        if (fp === undefined) return null
        try {
          const object = fp.object()
          const instance = fp.instance()
          return {
            key: `${object}:${instance ?? ''}`,
            depth: fp.depth(),
            item: selectionDeps().resolveObject(object, instance),
          }
        } finally {
          fp.free()
        }
      } catch {
        return null
      }
    }

    /**
     * ARMS the Tape Measure loupe gesture (round-3 playtest finding 4)
     * instead of committing this press immediately. Resolves and caches
     * THIS press's own snap/ray — the fallback commit for a plain quick tap
     * (never overwritten, since `loupeMove` doesn't track sub-slop drift
     * for an `armed` press — see `loupeGesture.ts`'s own doc) or a
     * slop-rejected drag (`onPointerMove`'s commit-at-rejection, replaying
     * exactly what an un-deferred press would have committed at
     * touch-down) — then starts the hold timer that engages the loupe if
     * the press survives `LOUPE_HOLD_MS` without exceeding `LOUPE_SLOP_PX`
     * of drift.
     */
    function armTapeLoupe(ev: PointerEvent, ray: Ray, viewportH: number, basis: ApertureBasis, grabEndpoint: 0 | 1 | null = null): void {
      // Defensive reset: a genuinely fresh press should never inherit a
      // stale gesture's state (controls disabled, overlay visible, a
      // pending timer) — every normal exit path already clears these, but
      // this makes a missed one merely redundant rather than a stuck loupe.
      cancelTapeLoupe()
      loupeGrabEndpoint = grabEndpoint
      const [px, py] = canvasPoint(ev)
      const tool = toolController.activeTool
      const constraint = 'snapConstraint' in tool
        ? (tool as { snapConstraint(ray?: Ray): SnapConstraint | null }).snapConstraint(ray)
        : null
      const { snap, fromKernel } = snapService.resolve(
        ray, viewportH, basis, constraint?.anchor, constraint?.lockAxis, constraint?.lockDirection, constraint?.constraintPlane, constraint?.offPlanePoints,
        undefined, constraint?.facesOnly, undefined, constraint?.seeThroughPoints, constraint?.fallbackPlane,
      )
      loupePressSnap = snap
      loupePressRay = ray
      loupeProbeSnap = snap
      loupeProbeRay = ray
      loupeProbeFromKernel = fromKernel
      // Narrow-aperture face-classification snap (adversarial review) — see
      // `loupePressFaceSnap`'s doc. Aperture scale 1 (the same override
      // `dispatchSelectPick` uses for Select's tap-to-inspect) so a casual
      // mid-face hold resolves as a face, not a stray nearby edge. Consulted
      // only by the clear-face isolate decision at engage. A selection pick
      // (`pick`), so points get no drawing-tool reach past that radius.
      loupePressFaceSnap = snapService.resolve(
        ray, viewportH, basis, constraint?.anchor, constraint?.lockAxis, constraint?.lockDirection, constraint?.constraintPlane, constraint?.offPlanePoints, 1,
        undefined, true, undefined, constraint?.fallbackPlane,
      ).snap
      loupeState = loupePress(px, py, performance.now())
      // Adversarial-review finding 4 — see `loupePointerId`'s own doc
      // comment.
      loupePointerId = ev.pointerId
      // Track the gesture even when the finger leaves the canvas — the
      // same reasoning as every other armed press in this file
      // (marqueeDrag/dragMove/annotationDrag above).
      renderer.domElement.setPointerCapture(ev.pointerId)
      // Touch has no hover (shop-mode playtest finding 3's own reasoning) —
      // a stationary hold needs the same live cue publish a plain tap
      // already gets under `readOnly`, or SnapDot/tooltip would never
      // appear until the finger moves.
      publishSnapCues(snap, tool)
      clearLoupeTimer()
      loupeTimerId = setTimeout(() => {
        loupeTimerId = null
        loupeState = loupeTick(loupeState, performance.now())
        if (loupeState.phase === 'engaged') {
          if (toolController.activeToolName === 'Tape Measure') {
            const tapeTool = toolController.activeTool as Tool & {
              capturingInput?(): boolean
              beginMoveEndpoint(i: 0 | 1): void
            }
            // Shop-mode playtest: decide what this HOLD does by target
            // (`classifyTapeHold`): grab an existing tape point, ISOLATE a
            // clear face (only when NOT mid-measurement — a face hold with a
            // point already down is the precise placement of the next point,
            // not an isolate), or magnify. The face test reads the NARROW
            // aperture `loupePressFaceSnap` (see its doc); the isolate node is
            // resolved from the LIVE press, not a stale chrome-timer node.
            const action = classifyTapeHold({
              grabEndpoint: loupeGrabEndpoint,
              midGesture: tapeTool.capturingInput?.() ?? false,
              onClearFace: isClearFaceSnap(loupePressFaceSnap, hiddenObjectIdsRef.current, hiddenInstanceIdsRef.current),
            })
            if (action === 'isolate' && loupePressRay !== null) {
              const node = resolveSelectableRef(loupePressFaceSnap, loupePressRay, selectionDeps())
              if (node !== null) {
                // No magnifier, no point: cancel the loupe so the release
                // commits nothing.
                onIsolateRequestRef.current?.(node)
                cancelTapeLoupe()
                scheduleRender()
                return
              }
              // Node didn't resolve — fall through to the magnifier.
            } else if (action === 'grab' && loupeGrabEndpoint !== null) {
              // A HELD grab on an existing endpoint re-places it (the engaged
              // loupe then drives it, committing on release through the same
              // funnel a plain placement uses).
              tapeTool.beginMoveEndpoint(loupeGrabEndpoint)
            }
          }
          engageTapeLoupeControls()
          updateLoupeOverlay(loupeState.x, loupeState.y, loupeProbeSnap, loupeProbeFromKernel)
          scheduleRender()
        }
      }, LOUPE_HOLD_MS)
    }

    /** Whether `snap` landed on a VISIBLE part — see `isVisiblePartSnap`.
     *  Shop Mode's Tape is a parts inspector: a tap that isn't on a visible
     *  part CANCELS the measurement rather than dropping a free-space point
     *  (shop-mode playtest: parts-only + tap-off cancels), and hidden geometry
     *  (e.g. a cut-list part hidden by default) is never a legal snap target —
     *  the same phantom-pick class the inspect card's own node gate closes. */
    function snapIsVisiblePart(snap: Snap | null): boolean {
      return isVisiblePartSnap(snap, hiddenObjectIdsRef.current, hiddenInstanceIdsRef.current)
    }


    /** Commits `snap`/`ray` through Tape Measure's own point-commit path
     *  (`Tool.onPointerDown`) — the funnel both surviving loupe outcomes (a
     *  quick tap and an engaged-hold release; a rejected drag no longer
     *  commits, see `onPointerMove`) pass through, so markers/readout behave
     *  exactly as a plain tap always has. A tap that isn't on a visible part
     *  instead CANCELS (`snapIsVisiblePart`, parts-only): `cancel()` clears
     *  the stage AND the persistent markers (its own `_notifyGesturePoints([])`).
     *  Guards against the active tool having changed mid-gesture (a second
     *  finger reaching the dock while the first still holds the canvas — the
     *  same defensive pattern `onPointerUp`'s `marqueeDrag`/`dragMove`
     *  handling uses). */
    function commitTapeLoupePoint(snap: Snap | null, ray: Ray | null): void {
      if (ray === null) return
      if (toolController.activeToolName !== 'Tape Measure') return
      const tool = toolController.activeTool as Tool & { cancel(): void }
      if (!snapIsVisiblePart(snap)) {
        tool.cancel()
        scheduleRender()
        return
      }
      tool.onPointerDown(snap, ray)
      scheduleRender()
    }

    /** Tears down an in-progress loupe gesture with NO commit — the
     *  `pointercancel`/window-blur paths, and the top of every fresh press
     *  as a defensive reset. Provably restores `controls.enabled` (see
     *  `restoreLoupeControls`'s own doc): unconditional, and idempotent —
     *  safe to call even when no loupe gesture is in progress. */
    function cancelTapeLoupe(): void {
      clearLoupeTimer()
      if (loupeState.phase === 'engaged') restoreLoupeControls()
      hideLoupeOverlay()
      loupeState = loupeCancel()
      loupePointerId = null
      loupeGrabEndpoint = null
    }

    /** Grab radius (canvas px) for a press landing ON an existing tape
     *  endpoint marker — shop-mode playtest ("move a tape point"). */
    const TAPE_ENDPOINT_GRAB_PX = 28
    /** Shop-mode playtest ("move a tape point"): if `(px,py)` (canvas-relative)
     *  landed on an endpoint of the last completed measurement, which one
     *  (0/1) — else `null`. The nearer endpoint within `TAPE_ENDPOINT_GRAB_PX`
     *  wins; a behind-camera endpoint is ignored. A HELD grab on the result
     *  re-places it (see `armTapeLoupe`'s `grabEndpoint`). */
    function hitTestTapeEndpoint(px: number, py: number): 0 | 1 | null {
      const tool = toolController.activeTool
      if (!('getMovableEndpoints' in tool)) return null
      const ends = (tool as {
        getMovableEndpoints(): { points: readonly (readonly [number, number, number])[] } | null
      }).getMovableEndpoints()
      if (ends === null) return null
      let best: 0 | 1 | null = null
      let bestDist = TAPE_ENDPOINT_GRAB_PX
      for (let i = 0; i < ends.points.length; i++) {
        const p = ends.points[i]
        const s = worldToScreenPx([p[0], p[1], p[2]])
        if (s.behind) continue
        const d = Math.hypot(s.x - px, s.y - py)
        if (d < bestDist) {
          bestDist = d
          best = i as 0 | 1
        }
      }
      return best
    }

    /**
     * The transformable node under `ray` — the drag-move arm and the transform
     * tools' auto-select. Reduces to the SAME shared resolver the Select click
     * uses (`resolveSelectableRef` via `selectionDeps`), so hover, click, and
     * drag can never diverge: a region's fill drags the region (never the solid
     * behind it), a line drags that line alone (the transform layer lifts a
     * curve run to its whole shape), a solid drags its selectable
     * ancestor, and a provenance-less/out-of-context snap resolves what is
     * actually under the ray — a far-plane-bounded, context-scoped solid.
     * Null when nothing movable is under the cursor.
     */
    function pickTransformableUnderCursor(ray: Ray): NodeRef | null {
      const { snap } = snapService.resolve(
        ray, el.clientHeight, apertureBasis(),
        undefined, undefined, undefined, undefined, undefined, undefined, undefined, true,
      )
      return resolveSelectableRef(snap, ray, selectionDeps())
    }

    /**
     * Auto-select for the transform tools (Move/Rotate/Scale): with an empty
     * selection, their first click picks whatever is under the cursor,
     * lifts it into the app selection (highlight + dock follow), and returns
     * it so the gesture proceeds on it immediately — selecting and moving is
     * one fluid motion, not a two-step Select-then-Move.
     */
    function acquireTransformTargets(ray: Ray): NodeRef[] | null {
      const node = pickTransformableUnderCursor(ray)
      if (node === null) return null
      onSelectRef.current?.(node, 'replace')
      scheduleRender()
      return [node]
    }

    /** Undo `acquireTransformTargets` once the gesture it served is over:
     * the click-taken selection empties again. */
    function releaseTransformTargets(): void {
      onSelectManyRef.current?.([], 'replace')
      scheduleRender()
    }

    /**
     * Guide auto-select for Move and Rotate (guideTarget.ts): the guide
     * under the first click is selected and transformed — the Select click's
     * own rule (`dispatchSelectPick`), so a drawn line lying along the guide
     * still wins and is left to `acquireTransformTargets`.
     */
    function acquireGuideTarget(ray: Ray): bigint | null {
      const g = pickGuideTarget(ray)
      if (g === null) return null
      onSelectGuideRef.current?.(g)
      scheduleRender()
      return g
    }

    /** The guide a Move or Rotate click at `ray` would take
     * (`acquireGuideTarget`), without selecting it — shared with the hover
     * highlight. */
    function pickGuideTarget(ray: Ray): bigint | null {
      // Any point along the ray projects to the clicked pixel, in either
      // projection.
      const ndc = new THREE.Vector3(...ray.origin)
        .add(new THREE.Vector3(...ray.direction))
        .project(camera)
      const g = pickGuide(ndc.x, ndc.y)
      if (g === null) return null
      const { snap } = snapService.resolve(
        ray, el.clientHeight, apertureBasis(),
        undefined, undefined, undefined, undefined, undefined, undefined, undefined, true,
      )
      const under = resolveSelectableRef(snap, ray, selectionDeps())
      if (under !== null && (under.kind === 'draft-edge' || under.kind === 'draft-curve')) return null
      if (componentLineUnder(ray)) return null
      return g
    }

    /** A guide transform landed (or a gesture on a guide ended): redraw the
     *  guides and select `guide` (null: none). */
    function landGuideTransform(guide: bigint | null): void {
      sceneRenderer.refreshGuides()
      // A landed transform is a document change like any other commit: dirty
      // marking, events and the one-time newer-data warning all follow it.
      // (A gesture that ended without landing changes nothing, and the
      // kernel's saved-mark answer keeps that clean.)
      onDocumentChangedRef.current?.()
      onSelectGuideRef.current?.(guide)
      scheduleRender()
    }

    // ------------------------------------------------------------------ click-acquire hover
    /** Identity of what the hover highlight currently shows (null: nothing),
     * so a pointer move over the same target rebuilds nothing. */
    let acquireHoverKey: string | null = null
    /** The "Locked" line for the node a click would pick up (Move, Rotate,
     *  Scale), shown beside the cursor like a tool's own `hoverHint` (OW-1). */
    let acquireHoverLock: string | null = null

    /**
     * Highlight what a click would pick up right now (types.ts
     * `ClickAcquire`): the active tool says whether it would take a guide
     * and/or a node from under the cursor, and the SAME pickers its click
     * runs (`pickGuideTarget`, `pickTransformableUnderCursor`) say which — so
     * the hover never shows something other than what the click takes.
     * `ray` is the pointer move's own; without one (a press, a key, the
     * camera or the selection changing under a parked cursor) it is rebuilt
     * at the pointer's last position against the camera as it is now, as
     * the click itself is (`heldPointerRay`). With the pointer outside the
     * canvas, mid-camera-gesture, or a button held, nothing is highlighted.
     * `force` rebuilds even an unchanged target (its geometry may have
     * changed under it).
     */
    function refreshAcquireHover(ray?: Ray, force = false): void {
      const spec = toolControllerRef.current?.activeTool.clickAcquire?.() ?? null
      let guide: bigint | null = null
      let annotation: bigint | null = null
      let node: NodeRef | null = null
      // The held-pointer ray is built only once nothing rules the pick out:
      // it asks the document what is under the pointer (`elementFromPoint`),
      // which forces a style and layout pass, and a camera gesture reaches
      // here on every frame it moves the view.
      if (spec !== null && pointerInsideCanvas && heldButtons === 0 && !cameraModeRef.current && !readOnlyRef.current) {
        const at = ray ?? heldPointerRay()
        if (at !== undefined) {
          if (spec.select === true) {
            // `at` is cast from the pointer's last position, so its NDC are
            // the ones the click would read.
            const ndc = lastPointerNdcRef.current
            const hit = ndc === null ? null : selectClickItem(ndc.ndcX, ndc.ndcY, at)
            if (hit !== null) {
              if (hit.item.kind === 'annotation') annotation = hit.item.id
              else if (hit.item.kind === 'guide') guide = hit.item.id
              else node = hit.item
            }
          } else {
            if (spec.guides) guide = pickGuideTarget(at)
            if (guide === null && spec.nodes) node = pickTransformableUnderCursor(at)
          }
        }
      }
      // A copy leaves what it copies where it is, so what may be copied is not
      // announced as locked.
      const armed = toolControllerRef.current?.activeTool
      const copying = armed !== undefined && 'currentCopyState' in armed &&
        (armed as { currentCopyState(): string }).currentCopyState() !== 'off'
      acquireHoverLock = node !== null && !(copying && copyAllowed(wasmScene, node))
        ? (lockHintFor(wasmScene, node)?.message ?? null)
        : null
      const activeInstance = activeInstanceOf(activeContextRef.current)
      const key = annotation !== null
        ? `annotation:${annotation}`
        : guide !== null
          ? `guide:${guide}`
          : node !== null ? `${nodeKey(node)}@${activeInstance ?? ''}` : null
      if (key === acquireHoverKey && !force) return
      acquireHoverKey = key
      if (key === null) {
        sceneRenderer.setHoverHighlight(null)
      } else {
        const sets = highlightSetsFor(node !== null ? [node] : [], highlightDeps(wasmScene))
        sceneRenderer.setHoverHighlight({
          objects: activeInstance === null ? sets.objects : [],
          instances: sets.instances,
          member: activeInstance !== null && sets.objects.length > 0
            ? { instance: activeInstance, memberIds: sets.objects }
            : null,
          sketches: sets.sketches,
          sketchInstance: activeInstance,
          draftSegments: sets.draftSegments,
          guide,
          annotation,
        })
      }
      scheduleRender()
    }
    refreshAcquireHoverRef.current = refreshAcquireHover
    let hoverRepickQueued = false
    /**
     * `refreshAcquireHover` with a rebuild, once the current task is done: a
     * hide, show or isolation reaches this viewport first and the kernel's
     * snap/pick registration only after (`App.pushUnionHidden`,
     * `syncKernelHidden`), in the same task, and a re-pick in between would
     * still miss a solid just shown.
     */
    function queueHoverRepick(): void {
      if (hoverRepickQueued) return
      hoverRepickQueued = true
      queueMicrotask(() => {
        hoverRepickQueued = false
        if (mutationReplayDisposed) return
        refreshAcquireHover(undefined, true)
      })
    }
    /** A fresh ray at the pointer's last position for the current camera.
     * Not `lastRayRef`: that ray was built for the camera of the last pointer
     * move, and a wheel zoom, a Scene tween or Fly may have moved it since.
     * Undefined when that position no longer shows the canvas: a dock or
     * panel inside the canvas's bounds, or an overlay come up over it, is
     * there instead (`pointerInsideCanvas` only knows about the bounds). */
    function heldPointerRay(): Ray | undefined {
      const ndc = lastPointerNdcRef.current
      if (ndc === null) return undefined
      const at = document.elementFromPoint(pointerRestClient.x, pointerRestClient.y)
      if (at === null || !renderer.domElement.contains(at)) return undefined
      // A pose set by `lookAt`/the controls reaches `matrixWorld` only at render.
      camera.updateMatrixWorld()
      return makeWorldRay(ndc.ndcX, ndc.ndcY, camera)
    }
    /** Drop the hover highlight — a camera gesture or a held button owns the
     * pointer, so no click is about to land. */
    function clearAcquireHover(): void {
      if (acquireHoverKey === null) return
      acquireHoverKey = null
      sceneRenderer.setHoverHighlight(null)
      scheduleRender()
    }

    /**
     * "Plain objects are immediately editable": may a draw tool
     * (Line/Rectangle/Circle/Polygon/Arc) draw directly on this picked face?
     * Injected into the draw tools (which only know an entered-object id)
     * because the answer depends on the full context path:
     *
     * - Inside an entered object: only that object's faces.
     * - Inside an entered component instance: that instance's member faces.
     * - Top level / inside a group: yes iff the pick RESOLVES to the plain
     *   object itself — i.e. the object is not wrapped by a group or
     *   instance at this level. Groups and Components keep their explicit
     *   double-click editing step.
     *
     * An open session with no object context pushed on top keeps
     * `activeContext` empty (it edits at the top level), so the top-level
     * branch below is the one an in-session draw usually takes; scoping it
     * to the session's own scope keeps a draw tool from starting a fresh
     * sketch on a face OUTSIDE the session (the kernel would refuse the
     * eventual extrude/fold as `ExplodeSessionScope` — this keeps the draw
     * from ever starting).
     */
    function faceDrawEligible(objectId: bigint, instanceId: bigint | undefined): boolean {
      const ctx = activeContextRef.current
      const deepest = ctx.length > 0 ? ctx[ctx.length - 1] : null
      if (deepest?.kind === 'object') {
        return instanceId === undefined && objectId === deepest.id
      }
      if (deepest?.kind === 'instance') {
        return instanceId === deepest.id
      }
      const resolved = resolvePickToSelectable(
        wasmScene, objectId, ctx, instanceId, sessionScopeFor(ctx),
      )
      return resolved !== null && resolved.kind === 'object' && resolved.id === objectId
    }

    /**
     * Push/Pull's eligibility: everything a draw tool may draw on, plus a face
     * reached through a placement of a LINKED set. That pushes the shared
     * shape for this one gesture (the commit routes through the placement),
     * with no context to enter first, so every copy follows. Other components
     * keep the double-click-to-edit rule; so does a linked copy while a group
     * or component is open, because the kernel refuses a push there.
     */
    function linkedPlacementEligible(objectId: bigint, instanceId: bigint | undefined): boolean {
      return linkedPlacementPickEligible(
        wasmScene,
        activeContextRef.current,
        sessionStackRef.current.length > 0,
        objectId,
        instanceId,
      )
    }

    /**
     * Flip's mirror-plane faces: any face the user could select or edit in
     * the current scope, not only the plain objects a draw tool may draw on.
     * A face of a group or component at the top level is a fine mirror plane;
     * a face outside the open group, component, or object is not. Hidden
     * geometry is already absent from the kernel pick.
     */
    function flipFaceEligible(objectId: bigint, instanceId: bigint | undefined): boolean {
      if (isPickHidden(hiddenObjectIdsRef.current, hiddenInstanceIdsRef.current, objectId, instanceId)) return false
      if (faceDrawEligible(objectId, instanceId)) return true
      const ctx = activeContextRef.current
      return resolvePickToSelectable(wasmScene, objectId, ctx, instanceId, sessionScopeFor(ctx)) !== null
    }

    /**
     * Slice's placements: any component or linked copy that is directly
     * selectable here (at the top level, in the entered group, or in the open
     * editing session). The cut goes to the shared shape.
     */
    function slicePlacementEligible(objectId: bigint, instanceId: bigint | undefined): boolean {
      if (instanceId === undefined) return false
      const ctx = activeContextRef.current
      const resolved = resolvePickToSelectable(wasmScene, objectId, ctx, instanceId, sessionScopeFor(ctx))
      return resolved !== null && resolved.kind === 'instance' && resolved.id === instanceId
    }

    function pushPullEligible(objectId: bigint, instanceId: bigint | undefined): boolean {
      return faceDrawEligible(objectId, instanceId) || linkedPlacementEligible(objectId, instanceId)
    }

    // Marquee drag state (Select tool, top-level context only). Armed on
    // pointerdown; becomes active past a small threshold. While armed, the
    // click-pick is DEFERRED to pointerup so a drag can become a marquee
    // instead of selecting whatever was under the initial press.
    const MARQUEE_DRAG_THRESHOLD_PX = 5
    interface MarqueeDrag {
      startX: number
      startY: number
      /** The press's modifier matrix, applied to the swept nodes on release. */
      mode: SelectMode
      active: boolean
      /** Live direction of the drag: right-to-left is a crossing selection. */
      crossing: boolean
      /** The arming pointer: other pointers' moves never drive this gesture. */
      pointerId: number
    }
    let marqueeDrag: MarqueeDrag | null = null

    // Shop Mode's stand-in for the marquee above (round-3 playtest finding
    // 1): `readOnly` has no multi-select, so a top-level press there must
    // never arm the real marquee (no rubber-band overlay, no
    // `computeMarqueeSelection` outcome) — but the deferred tap-pick on a
    // plain release still has to work (tap-to-inspect), and a drag still has
    // to reach OrbitControls untouched so it orbits. This tracks exactly the
    // press-position/threshold bookkeeping the marquee needs for that
    // distinction, with nothing else: no overlay, no additive flag, no
    // selection-rect math. Deliberately a separate variable rather than
    // reusing `marqueeDrag` with a "readOnly" flag threaded through its
    // overlay/selection code — keeping it apart makes the exclusion
    // structurally impossible to reach, not just conditionally suppressed.
    interface DeferredTapDrag {
      startX: number
      startY: number
      active: boolean
      /** The pointer that ARMED this press (adversarial-review finding 4) —
       *  mirrors `fovDragPointerId`'s exact pattern (camera-playtest2
       *  finding 4, see that variable's own doc comment): every subsequent
       *  touch of this state (move/up/cancel/a fresh pointerdown) checks
       *  this before acting, so a second finger's own events can never
       *  advance, resolve, or steal a gesture it didn't arm. */
      pointerId: number
    }
    let deferredTapDrag: DeferredTapDrag | null = null

    // ------------------------------------------------------------- Tape loupe
    // Round-3 playtest finding 4: Tape Measure's own commit-on-press gesture
    // (every click stage — TapeMeasureTool's module doc) makes fat-finger
    // placement on a thin part or a cluster of nearby endpoints unreliable.
    // Under `readOnly`, a Tape Measure press ARMS this state machine
    // (`loupeGesture.ts`) instead of committing immediately: held ≥300ms
    // with <10px of drift ENGAGES a magnified, camera-frozen probe that
    // tracks the finger until release, which commits the FINAL probed
    // snap/ray through the tool's normal `onPointerDown` — the same commit
    // path a plain tap always used, just deferred to whenever the gesture's
    // true nature resolves rather than fired at raw touch-down. A quick tap
    // (released before either threshold) or a real drag (slop broken before
    // the hold engages) fall back to exactly what an un-deferred press
    // already did — see the pointerdown/pointermove wiring below for how
    // each of the three outcomes replays the original behavior.
    let loupeState: LoupeState = LOUPE_IDLE
    /** The pointer that ARMED the current `loupeState` (adversarial-review
     *  finding 4) — mirrors `fovDragPointerId`'s exact pattern
     *  (camera-playtest2 finding 4, see that variable's own doc comment):
     *  a second finger's own down/move/up/cancel must never touch a loupe
     *  gesture it didn't arm. `null` whenever `loupeState.phase === 'idle'`. */
    let loupePointerId: number | null = null
    let loupeTimerId: ReturnType<typeof setTimeout> | null = null
    /** The snap/ray resolved at the ORIGINAL press position — what a
     *  rejected (drag-past-slop) hold commits, replicating the un-deferred
     *  gesture's own press-time commit bit-for-bit. */
    let loupePressSnap: Snap | null = null
    let loupePressRay: Ray | null = null
    /** A SEPARATE narrow-aperture (mouse-tuned) snap at the press position,
     *  resolved only to classify the Tape HOLD's target as a clear FACE vs an
     *  edge (shop-mode playtest adversarial review): Tape's own placement snap
     *  (`loupePressSnap`) uses the touch-WIDENED aperture, which resolves
     *  `'edge'` for most casual mid-face taps on a phone — reusing it would
     *  make "hold a clear face to isolate" almost never fire. See
     *  `isClearFaceSnap`. */
    let loupePressFaceSnap: Snap | null = null
    /** The MOST RECENTLY resolved snap/ray while a loupe gesture (armed or
     *  engaged) is in progress — kept live by the general pointermove path
     *  below (which already resolves one every move for Tape Measure's own
     *  hover preview; this just remembers the latest one rather than
     *  issuing a second redundant wasm call). What a quick tap OR an
     *  engaged release commits. */
    let loupeProbeSnap: Snap | null = null
    let loupeProbeRay: Ray | null = null
    /** Whether `loupeProbeSnap` is a real kernel candidate rather than the
     *  bare ground/plane ray fallback (`SnapService.resolve`'s own
     *  `fromKernel`) — the loupe overlay's "acquired" signal (terracotta
     *  dot + label), same distinction `updateLoupeOverlay` documents. */
    let loupeProbeFromKernel = false
    /** Shop-mode playtest ("move a tape point"): which existing measurement
     *  endpoint (0/1) the arming press landed on, or `null` for a normal
     *  press. When a grab press survives to ENGAGE, the loupe re-places that
     *  endpoint (`TapeMeasureTool.beginMoveEndpoint`) instead of dropping a
     *  new point. Reset by `cancelTapeLoupe`/`onPointerUp`'s loupe teardown. */
    let loupeGrabEndpoint: 0 | 1 | null = null

    function clearLoupeTimer(): void {
      if (loupeTimerId !== null) {
        clearTimeout(loupeTimerId)
        loupeTimerId = null
      }
    }

    // Drag-to-move (Select tool): a press on a movable node arms this instead
    // of the marquee. Past the drag threshold the gesture is handed to a
    // one-shot Move tool (`beginDragMove`); a sub-threshold release is still
    // a plain click (top level defers it to pointerup exactly like the
    // marquee path; in-context the press already click-picked). The tool
    // SPRINGS BACK to Select on release — matching OS drag muscle memory —
    // so the tool rail never leaves Select.
    interface DragMove {
      startX: number
      startY: number
      /** The ray of the original press — the Move base point on activation. */
      pressRay: Ray
      /** What the drag moves: the whole selection when the pressed node was
       * already part of it, else just the pressed node (OS convention). */
      nodes: NodeRef[]
      /** The selected guides the whole-selection drag carries (else none). */
      guides: bigint[]
      active: boolean
      /** Top-level presses defer their click-pick to pointerup (mirrors the
       * marquee); in-context presses already dispatched it. */
      deferClick: boolean
    }
    let dragMove: DragMove | null = null

    // Click-drag-release for two-point tools (GitHub #52b, dragCommit.ts):
    // a press that starts a participating tool's gesture arms the gate; a
    // release past the drag threshold is delivered as the second click.
    // `dragCommitHoldsControls` records that the gate switched OrbitControls
    // off for a TOUCH press (a mouse left button never orbits under a tool —
    // `mouseButtons.LEFT` is null — but `touches.ONE` still rotates), so
    // `endDragCommit` can switch it back on from every exit path.
    const dragCommitGate = new DragCommitGate()
    let dragCommitHoldsControls = false
    /** The pointer whose press the active tool last received, so that only its
     *  own `pointercancel` ends a drag the tool commits on release. */
    let toolPressPointerId: number | null = null
    function releaseDragCommitControls(): void {
      if (!dragCommitHoldsControls) return
      dragCommitHoldsControls = false
      controls.enabled = true
    }
    /** Drop an armed click-drag-release press (pointercancel, blur, tool
     *  switch, a fresh press) and give the camera its touch drag back. */
    function endDragCommit(): void {
      dragCommitGate.cancel()
      releaseDragCommitControls()
    }

    // Annotation offset/leader drag (docs/design/dimensions-text.md "Tools
    // & UX": "drag moves the offset/text placement"). A press directly on
    // the picked annotation (see `pickAnnotation` below) arms this; past
    // `exceedsDragThreshold` (the same threshold `dragMove` uses) it goes
    // `active` and live-previews the new placement, committed in ONE kernel
    // call on release (never per-move — that would flood undo with one step
    // per mouse-move frame). A sub-threshold release is a plain click — the
    // annotation is already selected (done at arm time), nothing to commit.
    interface AnnotationDrag {
      id: bigint
      snapshot: AnnotationSnapshot
      startX: number
      startY: number
      active: boolean
    }
    let annotationDrag: AnnotationDrag | null = null
    let annotationDragPreview: THREE.LineSegments | null = null

    // The in-viewport text editor's pending target (docs/design/
    // dimensions-text.md): either an existing annotation's text being
    // edited (double-click), or a brand-new leader the Text tool just
    // placed but hasn't been worded yet. `ViewportApi.commitAnnotationEditorText`/
    // `cancelAnnotationEditor` resolve against this — the parent (App.tsx)
    // only ever passes typed TEXT through, never annotation internals.
    type PendingAnnotationEdit =
      | { kind: 'edit'; id: bigint; initialText: string }
      | { kind: 'new-leader'; leader: PlacedLeader }
    let pendingAnnotationEdit: PendingAnnotationEdit | null = null

    function _clearAnnotationDragPreview(): void {
      if (annotationDragPreview === null) return
      annotationDragPreview.geometry.dispose()
      if (annotationDragPreview.material instanceof THREE.Material) annotationDragPreview.material.dispose()
      previewGroup.remove(annotationDragPreview)
      annotationDragPreview = null
    }

    /** Resolve the world point the annotation's offset/leader should follow
     * for `ray`, projected onto the geometrically relevant plane: the
     * dimension's own plane (linear), the captured circle's plane (radial),
     * or a camera-facing plane through the anchor (leader — it has no
     * natural plane of its own, so it drags freely relative to the view,
     * matching a billboarded label). `null` only for a degenerate ray
     * (parallel to the plane — an edge-on view), which simply leaves the
     * preview at its last position. */
    function _resolveAnnotationDragPoint(snapshot: AnnotationSnapshot, ray: Ray): V3 | null {
      if (snapshot.kind === 'linear') {
        return rayPlaneIntersect(ray.origin, ray.direction, snapshot.a.point, [
          snapshot.plane[3], snapshot.plane[4], snapshot.plane[5],
        ])
      }
      if (snapshot.kind === 'radial') {
        return rayPlaneIntersect(ray.origin, ray.direction, snapshot.curveCenter, [
          snapshot.curvePlane[3], snapshot.curvePlane[4], snapshot.curvePlane[5],
        ])
      }
      camera.getWorldDirection(cameraForwardV)
      return rayPlaneIntersect(ray.origin, ray.direction, snapshot.anchor.point, [
        cameraForwardV.x, cameraForwardV.y, cameraForwardV.z,
      ])
    }

    /** Rebuild the drag preview line from `snapshot` with its offset/leader
     * replaced by the drag-derived one — a plain (non-fat) rubber-band line
     * in the shared preview group, matching every other tool's live-drag
     * preview (never the committed annotationsGroup rendering, which stays
     * on the pre-drag geometry until release). */
    function _updateAnnotationDragPreview(snapshot: AnnotationSnapshot, cursorWorld: V3): void {
      _clearAnnotationDragPreview()
      let positions: number[]
      if (snapshot.kind === 'linear') {
        const dir = subV3(snapshot.b.point, snapshot.a.point)
        const len = Math.hypot(dir[0], dir[1], dir[2])
        const offset = len > 1e-9
          ? perpComponentV3(subV3(cursorWorld, snapshot.a.point), [dir[0] / len, dir[1] / len, dir[2] / len])
          : snapshot.offset
        const a1 = addV3(snapshot.a.point, offset)
        const b1 = addV3(snapshot.b.point, offset)
        positions = [...snapshot.a.point, ...a1, ...snapshot.b.point, ...b1, ...a1, ...b1]
      } else if (snapshot.kind === 'radial') {
        const normal: V3 = [snapshot.curvePlane[3], snapshot.curvePlane[4], snapshot.curvePlane[5]]
        const leaderDir = perpComponentV3(subV3(cursorWorld, snapshot.anchor.point), normal)
        positions = [...snapshot.anchor.point, ...addV3(snapshot.anchor.point, leaderDir)]
      } else {
        const offset = subV3(cursorWorld, snapshot.anchor.point)
        positions = [...snapshot.anchor.point, ...addV3(snapshot.anchor.point, offset)]
      }
      const geo = new THREE.BufferGeometry()
      geo.setAttribute('position', new THREE.BufferAttribute(new Float32Array(positions), 3))
      const mat = new THREE.LineBasicMaterial({ color: 0x4d90ff, depthTest: false })
      annotationDragPreview = new THREE.LineSegments(geo, mat)
      previewGroup.add(annotationDragPreview)
    }

    /** Commit the drag's final placement (one kernel call, one undo step)
     * and clear the preview + drag state. */
    function _commitAnnotationDrag(id: bigint, snapshot: AnnotationSnapshot, cursorWorld: V3 | null): void {
      _clearAnnotationDragPreview()
      if (cursorWorld === null) return
      if (snapshot.kind === 'linear') {
        const dir = subV3(snapshot.b.point, snapshot.a.point)
        const len = Math.hypot(dir[0], dir[1], dir[2])
        if (len < 1e-9) return
        const offset = perpComponentV3(subV3(cursorWorld, snapshot.a.point), [dir[0] / len, dir[1] / len, dir[2] / len])
        commitAnnotationText(wasmScene, id, { ...snapshot, offset }, initialEditorText(snapshot))
      } else if (snapshot.kind === 'radial') {
        const normal: V3 = [snapshot.curvePlane[3], snapshot.curvePlane[4], snapshot.curvePlane[5]]
        const leaderDir = perpComponentV3(subV3(cursorWorld, snapshot.anchor.point), normal)
        commitAnnotationText(wasmScene, id, { ...snapshot, leaderDir }, initialEditorText(snapshot))
      } else {
        const offset = subV3(cursorWorld, snapshot.anchor.point)
        commitAnnotationText(wasmScene, id, { ...snapshot, offset }, snapshot.text)
      }
      sceneRenderer.refreshAnnotations()
      onDocumentChangedRef.current?.()
    }

    function _cancelAnnotationDrag(): void {
      _clearAnnotationDragPreview()
      annotationDrag = null
    }

    /** Abandon an armed/active drag-move (Esc, focus loss, pointercancel). */
    function abortDragMove(): void {
      if (dragMove === null) return
      const wasActive = dragMove.active
      dragMove = null
      if (wasActive) {
        toolController.activeTool.cancel()
        // oxlint-disable-next-line lingui/no-unlocalized-strings -- tool names are identifiers
        switchToolRef.current?.('Select')
      }
    }

    const marqueeOverlay = document.createElement('div')
    marqueeOverlay.setAttribute('data-testid', 'viewport-marquee-overlay')
    marqueeOverlay.style.position = 'absolute'
    marqueeOverlay.style.display = 'none'
    marqueeOverlay.style.pointerEvents = 'none'
    marqueeOverlay.style.boxSizing = 'border-box'
    marqueeOverlay.style.background = 'rgba(74, 144, 226, 0.12)'
    marqueeOverlay.style.zIndex = '5'
    if (el.style.position === '') el.style.position = 'relative'
    el.appendChild(marqueeOverlay)

    // ---------------------------------------------------------- Tape loupe DOM
    // Round-3 playtest finding 4. Plain imperative DOM appended to `el`,
    // the same pattern as `marqueeOverlay` above — not React-owned, so the
    // render-loop hook below (which has to run synchronously right after
    // `renderer.render()`, in the SAME animation frame — see that hook's own
    // doc comment for why) can update it without waiting on a React
    // re-render. `pointerEvents:'none'` throughout: the loupe is read-only
    // feedback, never an input target.
    const LOUPE_DIAMETER_PX = 120
    const LOUPE_RADIUS_PX = LOUPE_DIAMETER_PX / 2
    const LOUPE_FINGER_OFFSET_PX = 90
    const LOUPE_ZOOM = 2.5
    /** Side length (canvas CSS px) of the source region copied INTO the
     *  loupe — sized so it fills the circle exactly at `LOUPE_ZOOM`. */
    const LOUPE_SOURCE_PX = LOUPE_DIAMETER_PX / LOUPE_ZOOM

    const loupeOverlay = document.createElement('div')
    loupeOverlay.setAttribute('data-testid', 'tape-loupe')
    loupeOverlay.style.position = 'absolute'
    loupeOverlay.style.display = 'none'
    loupeOverlay.style.pointerEvents = 'none'
    loupeOverlay.style.width = `${LOUPE_DIAMETER_PX}px`
    loupeOverlay.style.height = `${LOUPE_DIAMETER_PX}px`
    loupeOverlay.style.borderRadius = '50%'
    loupeOverlay.style.overflow = 'hidden'
    loupeOverlay.style.border = '2px solid var(--shop-accent, #c1652f)'
    loupeOverlay.style.boxShadow = '0 10px 28px -10px rgba(27,26,23,.6)'
    loupeOverlay.style.background = '#1b1a17'
    loupeOverlay.style.zIndex = '16'
    el.appendChild(loupeOverlay)

    // The magnified copy itself — a 2D canvas `drawImage`d from the WebGL
    // canvas (see `copyLoupeSource` below for the technique and why it has
    // to run inside the render loop). Backing store oversampled 2× the CSS
    // size for a HiDPI-sharp result without querying `devicePixelRatio` at
    // every frame — the SOURCE sampling already accounts for the real
    // backing-store scale (`copyLoupeSource`), so this is purely about the
    // DESTINATION's own crispness.
    const loupeCanvas = document.createElement('canvas')
    loupeCanvas.width = LOUPE_DIAMETER_PX * 2
    loupeCanvas.height = LOUPE_DIAMETER_PX * 2
    loupeCanvas.style.width = '100%'
    loupeCanvas.style.height = '100%'
    loupeCanvas.style.display = 'block'
    loupeOverlay.appendChild(loupeCanvas)
    const loupeCtx = loupeCanvas.getContext('2d')

    // Fixed crosshair, dead center — marks the raw finger position the
    // magnified region is centered on (the copy is always centered there,
    // by construction, so this never needs repositioning, only the dot
    // below does).
    const loupeCrosshairH = document.createElement('div')
    loupeCrosshairH.style.cssText =
      // oxlint-disable-next-line lingui/no-unlocalized-strings -- CSS text, not copy
      'position:absolute; left:0; top:50%; width:100%; height:1px; background:rgba(255,255,255,.85); transform:translateY(-0.5px);'
    loupeOverlay.appendChild(loupeCrosshairH)
    const loupeCrosshairV = document.createElement('div')
    loupeCrosshairV.style.cssText =
      // oxlint-disable-next-line lingui/no-unlocalized-strings -- CSS text, not copy
      'position:absolute; top:0; left:50%; width:1px; height:100%; background:rgba(255,255,255,.85); transform:translateX(-0.5px);'
    loupeOverlay.appendChild(loupeCrosshairV)

    // The acquired-snap dot — offset from center by the snap's OWN screen
    // position relative to the finger, magnified by the same LOUPE_ZOOM
    // (`updateLoupeOverlay` below) — hidden entirely when nothing is
    // acquired (a bare ground/plane fallback, `fromKernel === false`, isn't
    // a "found" target).
    const loupeDot = document.createElement('div')
    loupeDot.style.cssText =
      /* oxlint-disable lingui/no-unlocalized-strings -- CSS text, not copy */
      'position:absolute; left:50%; top:50%; width:10px; height:10px; border-radius:50%; ' +
      'background:var(--shop-accent, #c1652f); border:1.5px solid rgba(255,255,255,.9); ' +
      'transform:translate(-50%,-50%); display:none;'
      /* oxlint-enable lingui/no-unlocalized-strings */
    loupeOverlay.appendChild(loupeDot)

    // Cheap reuse of InferenceTooltip's own kind→label text (finding 4's
    // own "plus the existing InferenceTooltip text if cheap") — NOT the
    // positioned `InferenceTooltip` component itself, which anchors off the
    // raw snap's screen position (under the finger, exactly where the loupe
    // exists to look AWAY from); this renders the same label text inside
    // the loupe's own overlay instead.
    const loupeLabel = document.createElement('div')
    loupeLabel.style.cssText =
      /* oxlint-disable lingui/no-unlocalized-strings -- CSS text, not copy */
      'position:absolute; left:0; right:0; bottom:4px; text-align:center; ' +
      'font-family:var(--font-family-ui); font-size:10px; font-weight:600; ' +
      'color:#fff; text-shadow:0 1px 2px rgba(0,0,0,.8); pointer-events:none;'
      /* oxlint-enable lingui/no-unlocalized-strings */
    loupeOverlay.appendChild(loupeLabel)

    /** Clamp a loupe-circle center coordinate so it never renders outside
     *  the canvas — "clamped on-screen" (finding 4). */
    function clampLoupeCenter(v: number, extent: number): number {
      return Math.min(Math.max(v, LOUPE_RADIUS_PX), Math.max(LOUPE_RADIUS_PX, extent - LOUPE_RADIUS_PX))
    }

    /**
     * Position + populate everything about the loupe overlay a plain DOM
     * write can handle for probe position `px`/`py` (canvas-CSS-px,
     * `canvasPoint`'s own coordinate space — `loupeOverlay` shares it,
     * being `el`'s child just like `marqueeOverlay`): the circle's own
     * clamped position, the acquired-snap dot's offset, and the label text.
     * The magnified CANVAS COPY is a separate, render-loop-only step
     * (`copyLoupeSource`) — this function never touches `loupeCtx`.
     */
    function updateLoupeOverlay(px: number, py: number, snap: Snap | null, fromKernel: boolean): void {
      const w = el.clientWidth
      const h = el.clientHeight
      const cx = clampLoupeCenter(px, w)
      const cy = clampLoupeCenter(py - LOUPE_FINGER_OFFSET_PX, h)
      loupeOverlay.style.left = `${cx - LOUPE_RADIUS_PX}px`
      loupeOverlay.style.top = `${cy - LOUPE_RADIUS_PX}px`
      loupeOverlay.style.display = 'block'

      // "a terracotta dot when a snap is acquired" (finding 4) — acquired
      // means a real kernel candidate, not the bare ground/plane ray
      // fallback that's available literally everywhere and represents no
      // found target (`SnapService.resolve`'s own `fromKernel` flag is
      // exactly this distinction, already computed by the caller).
      if (snap !== null && fromKernel) {
        const p = worldToPixels(new THREE.Vector3(snap.x, snap.y, snap.z))
        const dx = (p.x - px) * LOUPE_ZOOM
        const dy = (p.y - py) * LOUPE_ZOOM
        // The snap point itself may have scrolled outside the magnified
        // circle (a sticky/held snap can sit further from the raw ray than
        // the source region covers) — hidden rather than drawn clipped.
        if (Math.hypot(dx, dy) <= LOUPE_RADIUS_PX) {
          loupeDot.style.left = `${LOUPE_RADIUS_PX + dx}px`
          loupeDot.style.top = `${LOUPE_RADIUS_PX + dy}px`
          loupeDot.style.display = 'block'
        } else {
          loupeDot.style.display = 'none'
        }
        loupeLabel.textContent = inferenceKindLabel(snap.kind)
        loupeLabel.style.display = 'block'
      } else {
        loupeDot.style.display = 'none'
        loupeLabel.style.display = 'none'
      }
    }

    /**
     * The magnified copy itself — `drawImage`s the region of the WebGL
     * canvas around probe position `px`/`py` into the loupe's own 2D
     * canvas. MUST run synchronously right after `renderer.render()`,
     * still inside the SAME `render()` call (wired at this file's render
     * loop, not here) — the renderer runs with no `preserveDrawingBuffer`
     * (a real, deliberate perf cost this file avoids everywhere), so the
     * WebGL drawing buffer's contents are only guaranteed valid for the
     * remainder of the task that produced them; a React effect or any
     * independently-scheduled callback could run after the browser has
     * already presented (and is free to clear) that buffer. Copying HERE
     * is what keeps the result non-blank — verified empirically in the
     * loupe E2E spec (`shop-mode.spec.ts`), which samples a pixel from the
     * loupe canvas while engaged and asserts it isn't transparent.
     *
     * Copies only the SOURCE region actually needed (a `LOUPE_SOURCE_PX`
     * square around the probe, in device pixels) rather than the whole
     * canvas, and reads the renderer's OWN backing-store-to-CSS ratio
     * rather than trusting `window.devicePixelRatio` — `gpuCapability.ts`'s
     * capped pixel ratio for low-power GPUs can leave the two diverged.
     */
    function copyLoupeSource(px: number, py: number): void {
      if (loupeCtx === null) return
      const rect = renderer.domElement.getBoundingClientRect()
      if (rect.width === 0 || rect.height === 0) return
      const scaleX = renderer.domElement.width / rect.width
      const scaleY = renderer.domElement.height / rect.height
      const half = LOUPE_SOURCE_PX / 2
      const sx = (px - half) * scaleX
      const sy = (py - half) * scaleY
      const sw = LOUPE_SOURCE_PX * scaleX
      const sh = LOUPE_SOURCE_PX * scaleY
      loupeCtx.clearRect(0, 0, loupeCanvas.width, loupeCanvas.height)
      loupeCtx.drawImage(renderer.domElement, sx, sy, sw, sh, 0, 0, loupeCanvas.width, loupeCanvas.height)
    }

    function hideLoupeOverlay(): void {
      loupeOverlay.style.display = 'none'
      loupeDot.style.display = 'none'
      loupeLabel.style.display = 'none'
    }

    /**
     * Suppression mechanism (finding 4): `controls.enabled = false` for the
     * gesture's duration, rather than intercepting/`stopPropagation`-ing
     * the raw pointer events before OrbitControls' own listeners see them.
     * Chosen because it's provably restorable from ANY exit path — every
     * `onTapeLoupe*` handler below (release, cancel, pointercancel, window
     * blur) calls `restoreLoupeControls` unconditionally, and OrbitControls
     * itself re-checks `this.enabled` on every `pointermove`/`pointerup`
     * (not just at the initial `pointerdown`, `OrbitControls.js`'s own
     * `onPointerMove`/`onPointerUp`), so flipping it back to `true` mid- or
     * post-gesture resumes normal handling immediately with no stale
     * internal state to reconcile — unlike a capture/`stopPropagation`
     * approach, which would need to reason about exactly which future
     * events to keep suppressing and could strand the SUPPRESSION itself
     * active past the gesture if any one of those cancel/blur paths missed
     * a case. Within `readOnly`, only Select/Orbit/Tape Measure are
     * reachable (`isToolSwitchAllowedUnderReadOnly`), and none of them ever
     * sets `controls.enabled = false` themselves (only Position Camera/Look
     * Around/Walk do, all unreachable here) — so `true` is always the
     * correct value to restore to, unconditionally, with no prior value to
     * snapshot.
     */
    function engageTapeLoupeControls(): void {
      controls.enabled = false
    }
    function restoreLoupeControls(): void {
      controls.enabled = true
    }

    function canvasPoint(ev: PointerEvent): [number, number] {
      const r = renderer.domElement.getBoundingClientRect()
      return [ev.clientX - r.left, ev.clientY - r.top]
    }

    /** Window (L→R) and crossing (R→L) read as two different tools: solid blue
     * with a "Window" tag versus dashed green with a "Crossing" tag. */
    const marqueeChip = document.createElement('div')
    // oxlint-disable-next-line lingui/no-unlocalized-strings -- CSS, not user-facing text
    Object.assign(marqueeChip.style, {
      position: 'absolute', top: '0', left: '0', transform: 'translateY(-100%)',
      padding: '1px 6px', font: '600 11px system-ui, sans-serif', color: '#fff',
      whiteSpace: 'nowrap', borderRadius: '3px 3px 0 0',
    })
    marqueeOverlay.appendChild(marqueeChip)

    function updateMarqueeOverlay(x: number, y: number): void {
      if (marqueeDrag === null) return
      const rect = normalizedRect(marqueeDrag.startX, marqueeDrag.startY, x, y)
      const crossing = x < marqueeDrag.startX
      marqueeDrag.crossing = crossing
      marqueeHint = crossing ? 'crossing' : 'window'
      const color = crossing ? '#1e9e4a' : '#2d6cdf'
      marqueeOverlay.style.border = crossing ? `2px dashed ${color}` : `2px solid ${color}`
      marqueeOverlay.style.background = crossing ? 'rgba(30, 158, 74, 0.16)' : 'rgba(45, 108, 223, 0.16)'
      marqueeChip.style.background = color
      marqueeChip.textContent = crossing ? t`Crossing` : t`Window`
      marqueeChip.style.display = 'block'
      marqueeOverlay.style.left = `${rect.minX}px`
      marqueeOverlay.style.top = `${rect.minY}px`
      marqueeOverlay.style.width = `${rect.maxX - rect.minX}px`
      marqueeOverlay.style.height = `${rect.maxY - rect.minY}px`
      marqueeOverlay.style.display = 'block'
    }

    function clearMarquee(): void {
      marqueeDrag = null
      marqueeHint = null
      marqueeOverlay.style.display = 'none'
    }

    // ------------------------------------------------------------------ camera-mode tracking + FOV entry (camera.md §2, camera-playtest2.md §1-2)
    // Typed FOV entry (degrees or millimetres, fovUnits.ts) works WHENEVER
    // the Zoom camera mode is active — Camera ▸ Zoom / the Z shortcut / the
    // command palette all enter the same interactive Zoom tool, exactly
    // like SketchUp's own Zoom tool. There is no separate Field of View
    // menu entry (camera-playtest2.md §2 — Kurt's playtest call: FOV is
    // reachable only through Zoom, via typed entry or Shift-drag/wheel,
    // §3 below).
    let fovEntryBuffer: string | null = null

    /**
     * The VCB's resting (not-currently-typing) display while the Zoom
     * camera mode is active: the CURRENT fovDeg (both units — fovUnits.ts),
     * persistently — not only once typing starts (playtest finding 4b:
     * cursor FOV drags and a fresh Zoom activation left the VCB blank until
     * the user typed a digit). Blank whenever Zoom isn't active, or under
     * parallel projection (no lens to report). Never stomps a buffer that
     * IS actively being typed — every caller below clears `fovEntryBuffer`
     * first.
     */
    function refreshFovReadout(): void {
      if (fovEntryBuffer !== null) return
      onMeasurementRef.current?.(fovReadoutText(activeCameraTool, rig.projection, rig.fovDeg))
    }

    /** Parses the typed buffer via `parseFovEntry` (fovUnits.ts — degrees:
     * "45"/"45deg"/"45°"; focal length: "50mm", converted through the
     * 18mm-half-frame law) and applies it via `rig.setFov`; anything
     * `parseFovEntry` can't parse is silently discarded (Enter on garbage
     * input just closes the VCB, like SketchUp). `rig.setFov` clamps to
     * [MIN_FOV_DEG, MAX_FOV_DEG] — `refreshFovReadout` below always shows
     * the CLAMPED value, not the raw typed number, so e.g. a typed "5mm"
     * visibly lands on 120°/10.4mm rather than silently doing nothing. */
    function commitFovEntry(): void {
      if (fovEntryBuffer === null) return
      const entry = fovEntryBuffer
      const parsed = parseFovEntry(entry)
      if (parsed === null && /\d/.test(entry)) {
        // Reads but is no field of view ("0"): the entry stays, red, for
        // Backspace to correct.
        reportFovEntry(entry, cantReadEntry(entry))
        return
      }
      fovEntryBuffer = null
      if (parsed !== null) {
        rig.setFov(parsed.fovDeg)
        controls.update()
        scheduleRender()
      }
      refreshFovReadout()
    }

    function reportFovEntry(entry: string, blocked = typedEntryBlocked(entry, 'fov')): void {
      const report = onMeasurementRef.current
      if (report) reportTypedEntry(report, shownEntry(entry), blocked)
    }

    function cancelFovEntry(): void {
      if (fovEntryBuffer === null) return
      fovEntryBuffer = null
      refreshFovReadout()
    }

    /**
     * Whether the FOV typed entry takes `key` right now — the one reading
     * both `handleFovEntryKey` (which acts on it) and `isCapturingInput`
     * (App's keymap dispatcher) go by. The dispatcher needs it before the
     * buffer opens: the FIRST digit must start the entry, not run its
     * keymap command ("5" is Rotate).
     */
    function fovEntryCapturesKey(key: string, chord = false): boolean {
      if (activeCameraTool !== 'Zoom') return false
      // Field of View is a no-op under parallel projection (design §2) — a
      // parallel camera has no fov to set. The Zoom tool itself stays
      // reachable under parallel (Z / Camera ▸ Zoom is still a valid dolly
      // gesture there), so this must ALSO refuse to open a typed-digit
      // buffer here — otherwise typing while parallel silently overwrites
      // the persisted perspective fov with no visible feedback (parallel
      // ignores it), surfacing later as an unexplained camera jump the next
      // time the user toggles back to perspective.
      if (rig.projection === 'parallel') return false
      return isFovEntryKey(fovEntryBuffer !== null, key, chord)
    }

    /**
     * Routes a keydown to the FOV typed-entry buffer while the Zoom camera
     * mode is active. Returns true when the key was consumed (the caller
     * should treat it like a tool's own `capturesKey`/`onKey` handling —
     * `scheduleRender()` and stop further processing) — the shape a real
     * Tool would use, but Zoom has no Tool instance of its own to host it
     * (see the module doc above). A key that belongs to a text field or a
     * dialog is never the entry's, open or not; the entry stays as it was.
     */
    function handleFovEntryKey(ev: KeyboardEvent): boolean {
      if (keyboardBelongsToFieldOrDialog(ev.target)) return false
      if (!fovEntryCapturesKey(ev.key, ev.metaKey || ev.ctrlKey)) return false
      ev.preventDefault()
      if (ev.key === 'Enter') {
        const cls = openEntryClass(fovEntryBuffer ?? '', 'fov')
        if (cls === 'invalid' || cls === 'unfinished') reportFovEntry(fovEntryBuffer ?? '')
        else commitFovEntry()
      } else if (ev.key === 'Escape') {
        cancelFovEntry()
      } else if (ev.key === 'Backspace') {
        fovEntryBuffer = (fovEntryBuffer ?? '').slice(0, -1)
        reportFovEntry(fovEntryBuffer)
      } else {
        fovEntryBuffer = keptEntry(fovEntryBuffer ?? '', ev.key) + ev.key
        reportFovEntry(fovEntryBuffer)
      }
      return true
    }

    // ------------------------------------------------------------------ Zoom Window (camera.md §3)
    // A one-shot rectangle-drag camera mode (Camera ▸ Zoom Window / command
    // palette): reuses the marquee's rubber-band visuals, but reframes the
    // camera on release instead of selecting, then always springs back to
    // Select (`onToolRevertedRef`) — the drag-to-move one-shot's precedent,
    // except that gesture never actually LEAVES Select at the app-tool-state
    // level the way this one does (see `onToolReverted`'s doc comment).
    // `zoomWindowActive` is set true only while this specific camera mode is
    // engaged (the tool-switch below) and checked at the very top of
    // onPointerDown/Move/Up so it pre-empts both OrbitControls' native
    // handling (mouseButtons.LEFT stays null for this mode) and the normal
    // Select/geometry routing.
    let zoomWindowActive = false
    // Arm/drag decision logic lives in zoomWindowDrag.ts (pure, unit-tested —
    // see its doc comment); this closure only owns the DOM/pointer-capture
    // side effects and the actual camera reframe below.
    let zoomWindowDrag: ZoomWindowDragState | null = null

    function beginZoomWindowDrag(ev: PointerEvent): void {
      const [px, py] = canvasPoint(ev)
      zoomWindowDrag = beginZoomWindowDragState(px, py)
      // Track the drag even when it leaves the canvas.
      renderer.domElement.setPointerCapture(ev.pointerId)
    }

    /** Abandon an in-flight Zoom Window drag (Esc, focus loss) — reverts the
     * rectangle, no reframe. One-shot semantics preserved: this only cancels
     * the DRAG, not the surrounding camera mode — `zoomWindowActive` stays
     * true, so the mode remains armed for another attempt, mirroring
     * `clearMarquee` (aborting a marquee doesn't leave Select either); only a
     * COMPLETED drag or an explicit tool switch leaves Zoom Window. */
    function abortZoomWindowDrag(): void {
      zoomWindowDrag = null
      marqueeOverlay.style.display = 'none'
    }

    function updateZoomWindowDrag(ev: PointerEvent): void {
      if (zoomWindowDrag === null) return
      const [px, py] = canvasPoint(ev)
      const { state, rect } = updateZoomWindowDragState(zoomWindowDrag, px, py, (ev.buttons & 1) !== 0)
      if (state === null) {
        // The release happened outside our listeners (focus loss) — drop it,
        // no reframe (mirrors clearMarquee's equivalent path).
        abortZoomWindowDrag()
        return
      }
      zoomWindowDrag = state
      if (rect !== null) {
        // Always the "window" (solid) rubber-band styling — Zoom Window has
        // no crossing-selection analogue, so drag direction carries no
        // separate meaning the way it does for the Select marquee.
        marqueeOverlay.style.border = '1px solid #4a90e2'
        marqueeOverlay.style.background = 'rgba(74, 144, 226, 0.12)'
        marqueeChip.style.display = 'none'
        marqueeOverlay.style.left = `${rect.minX}px`
        marqueeOverlay.style.top = `${rect.minY}px`
        marqueeOverlay.style.width = `${rect.maxX - rect.minX}px`
        marqueeOverlay.style.height = `${rect.maxY - rect.minY}px`
        marqueeOverlay.style.display = 'block'
      }
    }

    function finishZoomWindowDrag(ev: PointerEvent): void {
      if (zoomWindowDrag === null) return
      const drag = zoomWindowDrag
      zoomWindowDrag = null
      marqueeOverlay.style.display = 'none'
      const [px, py] = canvasPoint(ev)
      const rect = finishZoomWindowDragRect(drag, px, py)
      if (rect !== null) applyZoomWindow(rect)
      // One-shot: always springs back to Select, whether the release
      // resolved to a real drag or was just a plain (sub-threshold) click.
      onToolRevertedRef.current?.()
    }

    /**
     * Reframe the camera onto `rect` (canvas CSS pixels) — Camera ▸ Zoom
     * Window's commit (design §3):
     *   - New `controls.target`: the existing snap/pick chain through the
     *     rect center, falling back to the CURRENT target's depth plane
     *     along the new ray when nothing is under it (a miss over open space
     *     still re-centers sensibly instead of aborting the zoom).
     *   - Perspective scales distance by `max(rectW/vpW, rectH/vpH)`;
     *     parallel scales the orthographic frustum by the same factor
     *     (`CameraRig.scaleOrthoFrustum`) — the eye direction is unchanged
     *     either way.
     */
    function applyZoomWindow(rect: MarqueeRect): void {
      const vpW = el.clientWidth
      const vpH = el.clientHeight
      if (vpW <= 0 || vpH <= 0) return
      const cx = (rect.minX + rect.maxX) / 2
      const cy = (rect.minY + rect.maxY) / 2
      const ndcX = (cx / vpW) * 2 - 1
      const ndcY = -(cy / vpH) * 2 + 1
      const ray = makeWorldRay(ndcX, ndcY, camera)

      // The geometry under the rectangle's center (`pickDepthAlongRay` —
      // a solid face, a sketch region, or a NEARBY ground hit), never the
      // snap resolver: that one never misses (it falls back to the
      // infinite ground plane), so a grazing rectangle used to re-target
      // hundreds of metres away and teleport the eye there.
      const depth = pickDepthAlongRay(ray)
      const rayOrigin = new THREE.Vector3(ray.origin[0], ray.origin[1], ray.origin[2])
      const rayDir = new THREE.Vector3(ray.direction[0], ray.direction[1], ray.direction[2])
      let newTarget: THREE.Vector3
      if (depth !== null) {
        newTarget = rayOrigin.clone().addScaledVector(rayDir, depth)
      } else {
        const viewDir = new THREE.Vector3()
        camera.getWorldDirection(viewDir)
        const denom = viewDir.dot(rayDir)
        const t = Math.abs(denom) > 1e-9
          ? viewDir.dot(controls.target.clone().sub(rayOrigin)) / denom
          : controls.getDistance()
        newTarget = rayOrigin.clone().addScaledVector(rayDir, t)
      }

      const scale = Math.max((rect.maxX - rect.minX) / vpW, (rect.maxY - rect.minY) / vpH)
      if (!(scale > 0)) return

      const oldDistance = controls.getDistance()
      const dir = new THREE.Vector3().subVectors(camera.position, controls.target).normalize()
      const newDepth = new THREE.Vector3().subVectors(camera.position, newTarget).dot(dir)
      controls.target.copy(newTarget)

      if (rig.projection === 'perspective') {
        const newDist = zoomWindowDistance(newDepth, scale, controls.minDistance)
        camera.position.copy(newTarget).addScaledVector(dir, newDist)
      } else {
        camera.position.copy(newTarget).addScaledVector(dir, oldDistance)
        rig.scaleOrthoFrustum(scale)
        // The same bounds every other ortho dolly path honors
        // (`orthoZoomBounds` via configureControls/syncWorldLengthViewState).
        // `controls.update()` below re-clamps too; this keeps the contract
        // explicit rather than relying on OrbitControls' internal branch.
        rig.orthographic.zoom = Math.min(controls.maxZoom, Math.max(controls.minZoom, rig.orthographic.zoom))
      }
      camera.updateProjectionMatrix()
      stopInertia(controls)
      controls.update()
      scheduleRender()
    }

    // ------------------------------------------------------------------ Shift+Zoom fov drag/wheel (camera-playtest2.md §3)
    // While the Zoom camera mode is active in perspective, a left-drag
    // begun with Shift held adjusts fov instead of dollying (eye fixed);
    // Shift+wheel does the same in smaller steps. The multiplicative law
    // and the fixed-at-press mode decision are pure/unit-tested in
    // fovDrag.ts — this section owns only the DOM side effects: pre-empting
    // OrbitControls, pointer capture, the cursor swap, and restoring
    // `MOUSE.DOLLY` on every exit path (release, Escape, focus loss,
    // pointer-capture loss, a tool switch away from Zoom).
    let fovDragState: FovDragState | null = null
    // The pointerId that armed the current `fovDragState` (finding 4,
    // camera-playtest2 review) — `updateFovDrag` only accepts events from
    // THIS pointer. Without it, a second concurrent pointer (a stray touch,
    // a second mouse-like device) moving while the drag is armed would drive
    // `rig.setFov` off ITS position instead of the arming pointer's, even
    // though it never went through the press-time mode decision at all.
    let fovDragPointerId: number | null = null

    /** Restore the Zoom tool's normal dolly binding AND cursor. Every exit
     * path from a Shift-fov gesture calls this (directly or via
     * `abortFovDrag`/`finishFovDrag`) — a leaked `mouseButtons.LEFT ===
     * null` here would silently stop Zoom's left-drag from dollying at
     * all, the same class of abort-path mode leak this branch has already
     * shipped once (see fovDrag.ts's module doc). No-op when Zoom isn't
     * the active camera tool — some callers (a tool switch, a projection
     * change) run this defensively after Zoom may already have been left,
     * and the switch's own per-case logic is what sets `mouseButtons.LEFT`
     * (and the cursor) in that case. `touches.ONE` (finding 2) shares the
     * exact same lifecycle and is restored to OrbitControls' own default
     * (`TOUCH.ROTATE` — the only value this file ever sets it to) right
     * alongside it. */
    function restoreZoomDollyBinding(): void {
      if (activeCameraTool !== 'Zoom') return
      controls.mouseButtons.LEFT = THREE.MOUSE.DOLLY
      controls.touches.ONE = THREE.TOUCH.ROTATE
      // Shift may still be held when the gesture ends (e.g. a plain
      // release with Shift still down) — show its cursor, not the plain
      // Zoom one, so the user isn't told Shift stopped doing anything.
      // oxlint-disable-next-line lingui/no-unlocalized-strings -- tool names are identifiers
      renderer.domElement.style.cursor = cursorFor(shiftFovCursorActive ? 'Zoom Window' : 'Zoom')
    }

    /** Abandon an in-flight Shift-fov drag with no commit — Escape, focus
     * loss, or pointer-capture loss (see the listeners wired below). The
     * fov stays wherever the drag last left it (matching Zoom Window's own
     * "abort cancels the GESTURE, not any already-applied change"
     * precedent — there is no un-set to roll back to, unlike Zoom Window's
     * rectangle).
     *
     * `pointerId`, when given, scopes the abort to the pointer that ARMED
     * the drag (findings 1+2, camera-playtest2 DELTA review): a
     * pointer-specific exit — release, cancel, or pointer-capture loss —
     * belongs to ONE DOM pointer, but `onPointerUp`/`onPointerCancel`/the
     * `lostpointercapture` listener are plain listeners on the canvas that
     * fire for EVERY pointer (capture only redirects the CAPTURING
     * pointer's OWN move/up events elsewhere; it does not stop other
     * pointers' events from reaching the same listener). Without this,
     * some OTHER pointer's own release/cancel/capture-loss — touch and pen
     * report `button === 0` too — would silently end a gesture it never
     * armed, and worse than ending it cleanly: `updateFovDrag` was already
     * scoped to the arming pointer, so the arming pointer's FURTHER
     * movement after the wrong end would be silently dropped (no further
     * fov change) while OrbitControls can't pick the gesture back up
     * either, since `mouseButtons.LEFT`/`touches.ONE` were never restored
     * mid-hold — the drag freezes rather than ending or handing off.
     * Callers with no pointer of their own to scope to — window blur, a
     * tool switch, a projection rebind, Escape — omit the argument and get
     * the old unconditional abort, which IS correct there: those are
     * program-level exits (not one pointer's own event) that must end the
     * gesture regardless of which pointer armed it. */
    function abortFovDrag(pointerId?: number): void {
      if (fovDragState === null) return
      if (pointerId !== undefined && pointerId !== fovDragPointerId) return
      fovDragState = null
      fovDragPointerId = null
      restoreZoomDollyBinding()
    }

    /** A completed drag/release — same cleanup as abort, kept as a
     * separately-named entry point so call sites read as what they mean
     * (release vs. abort), even though today they do the same thing. */
    function finishFovDrag(pointerId?: number): void {
      abortFovDrag(pointerId)
    }

    function updateFovDrag(ev: PointerEvent): void {
      if (fovDragState === null) return
      // Only the pointer that armed this drag may drive it (finding 4,
      // camera-playtest2 review) — a second concurrent pointer's moves are
      // simply ignored, exactly as if the gesture weren't watching them at
      // all; they neither advance nor abort the armed drag.
      if (ev.pointerId !== fovDragPointerId) return
      if ((ev.buttons & 1) === 0) {
        // The release happened outside our listeners (focus loss /
        // pointer-capture loss) — drop it, mirroring every other drag
        // state in this file (clearMarquee, abortDragMove,
        // updateZoomWindowDrag's own buttonsDown check).
        abortFovDrag()
        return
      }
      const [, py] = canvasPoint(ev)
      rig.setFov(fovDragValue(fovDragState, py))
      controls.update()
      // Readout tracks every tick (design §3) — refreshFovReadout already
      // refuses to stomp an in-progress typed buffer.
      refreshFovReadout()
      scheduleRender()
    }

    /**
     * Decides + arms a Shift-fov drag BEFORE OrbitControls' own pointerdown
     * handler runs — this is NOT the same as the `zoomWindowActive` check
     * at the top of `onPointerDown` below, and can't be: that check works
     * because `mouseButtons.LEFT` is already `null` from a PRIOR tool
     * switch by the time any press happens. Here the fov-vs-dolly decision
     * itself must be made from `ev.shiftKey` on THIS press, and
     * OrbitControls registers its own pointerdown listener directly on
     * `renderer.domElement` at construction time (`three.js`'s `connect()`)
     * — earlier than this component's own `onPointerDown` (wired up near
     * the end of this effect). Per the DOM spec, listeners on the SAME
     * target fire in REGISTRATION order regardless of the capture flag, so
     * a capture-phase listener added later on `renderer.domElement` itself
     * would NOT run first. Registering on `el` (the canvas's parent)
     * instead runs this during the CAPTURE phase, strictly before the
     * event ever reaches the canvas target — the same trick
     * `onCameraPointerDown` already relies on (window-level capture,
     * camera.md §1's `cameraDragActive` plumbing) — so by the time
     * OrbitControls reads `mouseButtons.LEFT`, it already sees `null` and
     * takes its own no-mapped-action path (no state change, no capture
     * conflict: it still calls `setPointerCapture` on the same element,
     * which is a harmless no-op once we already hold it).
     */
    function onFovDragPointerDownCapture(ev: PointerEvent): void {
      if (ev.button !== 0) return
      if (fovDragState !== null || zoomWindowActive) return
      if (activeCameraTool !== 'Zoom' || rig.projection !== 'perspective') return
      // The fixed-at-press mode decision (fovDrag.ts) — read from `ev.shiftKey`
      // exactly once, right here, and never re-evaluated for the rest of this
      // gesture (see decideFovDragMode's doc and the module doc's "MODE FIXED
      // AT PRESS" section for why).
      if (decideFovDragMode(ev.shiftKey) !== 'fov') return
      // A new fov drag supersedes any uncommitted typed VCB entry (finding 1,
      // camera-playtest2 review): `refreshFovReadout` refuses to overwrite an
      // open `fovEntryBuffer`, so without this, the readout would show stale
      // typed digits for the entire drag (a real camera change happening
      // underneath a frozen display) and a later Enter would silently discard
      // the whole drag by re-applying that stale typed value on top of it.
      // `cancelFovEntry` is the Escape-like discard (not a commit) — exactly
      // right here: the drag is a NEW gesture, not a completion of the typed
      // one. The invariant this establishes: the readout never shows a value
      // the camera does not actually have.
      cancelFovEntry()
      const [, py] = canvasPoint(ev)
      fovDragState = beginFovDrag(py, rig.fovDeg)
      fovDragPointerId = ev.pointerId
      controls.mouseButtons.LEFT = null
      // Touch routes through `controls.touches` (never `mouseButtons`) —
      // three.js's OrbitControls dispatches touchstart/touchmove through a
      // wholly separate internal state machine keyed off `touches.ONE`/`TWO`
      // (see OrbitControls.js's `onTouchStart`), so nulling `mouseButtons.LEFT`
      // alone leaves a Shift-held single-finger drag free to ALSO rotate the
      // camera natively — the eye moving is exactly what this feature promises
      // it won't do (finding 2, camera-playtest2 review). Pre-empt it the same
      // way, on the same capture-phase listener, restored alongside
      // `mouseButtons.LEFT` in `restoreZoomDollyBinding`. (A pen contact needs
      // no separate handling: OrbitControls routes any non-'touch' pointerType,
      // pen included, through the SAME `mouseButtons`-driven onMouseDown path
      // as the mouse — see onPointerDown's `event.pointerType === 'touch'`
      // branch — so it is already covered by the null above.)
      controls.touches.ONE = null
      renderer.domElement.setPointerCapture(ev.pointerId)
      // oxlint-disable-next-line lingui/no-unlocalized-strings -- tool names are identifiers
      renderer.domElement.style.cursor = cursorFor('Zoom Window')
    }

    /** Shift+wheel (design §3): same law, smaller steps, no press involved
     * — pre-empts OrbitControls' own wheel-dolly listener the same way as
     * the pointerdown capture above (registered on `el`, capture phase,
     * ahead of OrbitControls' bubble-phase listener on the canvas). */
    function onFovWheelCapture(ev: WheelEvent): void {
      if (fovDragState !== null || zoomWindowActive) return
      if (activeCameraTool !== 'Zoom' || rig.projection !== 'perspective' || !ev.shiftKey) return
      ev.preventDefault()
      // Immediate: the scroll-navigation and retarget listeners share this
      // element, and this tick is neither a pan nor a dolly.
      ev.stopImmediatePropagation()
      // Same finding-1 fix as the drag's own pointerdown: a wheel tick is
      // just as much a new gesture as a drag press, and shares the exact
      // same stale-readout/silently-discarded-change bug shape if a typed
      // buffer is left open underneath it.
      cancelFovEntry()
      rig.setFov(fovAfterWheel(rig.fovDeg, wheelDeltas(ev).deltaY))
      controls.update()
      refreshFovReadout()
      scheduleRender()
    }

    // ------------------------------------------------------------------ commit callbacks
    /**
     * Re-tessellate after a committed kernel mutation. With a `touched` hint
     * (single-object tool commits: push/pull, paint, move/rotate/scale of one
     * node) only the touched groups rebuild (`SceneRenderer.refreshTouched`);
     * without one (load/import/undo/redo/boolean/group/structural ops) the
     * full rebuild runs as before.
     */
    function handleSceneRefresh(touched?: RefreshTouched): void {
      // The document changed (a commit, undo/redo, a session opened or
      // closed): a mirrored gesture still in flight re-reads its sibling
      // frames on the next sync rather than drawing at stale poses.
      siblingPreview.invalidate()
      // The lit face's triangles are about to be rebuilt: the cue drawn from
      // the old ones goes, and the replay below re-lights what is under the
      // pointer now.
      faceCueLayer.clear()
      const wtMap = touched !== undefined
        ? sceneRenderer.refreshTouched(touched)
        : sceneRenderer.refresh()
      onSceneChangeRef.current?.(wtMap, touched?.objectIds)
      onDocumentChangedRef.current?.()
      // Every kernel-mutating path funnels through here (tool commits,
      // boolean/group/delete, undo, redo, harness ops) — a transform/
      // boolean/delete on a node can geometrically re-anchor or DETACH a
      // live annotation (docs/design/dimensions-text.md), so this is the
      // one place that guarantees the annotation render always follows,
      // rather than pairing `refreshAnnotations()` at every call site
      // individually (guides' `refreshGuides()` precedent — annotations
      // need the SAME breadth of coverage guides never did, since guides
      // are never re-anchored).
      sceneRenderer.refreshAnnotations()
      rebuildPartAxes()
      // While an explode session is open, every commit can grow the
      // session's scope (drawing a new solid mid-session folds in at close,
      // so it is session geometry from birth) — re-derive the pick-scope
      // set and dimming here at the shared commit choke point, not only at
      // the open/close/undo boundaries (delta-review finding: a solid
      // drawn mid-session was selectable in the Outliner but invisible to
      // viewport click/marquee/Select-All until the next boundary).
      if (sessionStackRef.current.length > 0) {
        refreshSessionScope()
      } else {
        updateHideRest()
      }
      queueAdmitVisibleModel()
      scheduleRender()
      // Re-poll the sketch hover probe against the cursor's last known
      // position right away so a stationary mouse across the mutation
      // doesn't leave the contextual dock showing a stale context (see
      // `reevaluateHoverNow`'s doc comment).
      reevaluateHoverNow()
      // The hovered target's geometry may have changed, or it may be gone.
      refreshAcquireHover(undefined, true)
      queueMutationReplay()
    }

    /**
     * After a document mutation, an idle draw tool's hover (its plane patch,
     * hint and snap) may describe a sketch or face that just went away or
     * appeared under a parked pointer: replay it at the held pointer
     * (`reResolveAtHeldPointer`, which keeps its own pointer-presence
     * gates), the way the camera settling or an idle key does. Only for a
     * tool that follows the view, and only when it is idle (a gesture's
     * preview is not hover). Deferred to a microtask, once however many
     * refreshes one event made: a tool commit refreshes the scene from
     * inside the tool's own press or key handler, which must finish before
     * the tool sees another move.
     */
    function queueMutationReplay(): void {
      if (mutationReplayQueued) return
      mutationReplayQueued = true
      queueMicrotask(() => {
        mutationReplayQueued = false
        if (mutationReplayDisposed) return
        const tool = toolController.activeTool
        if (!(followsViewPlane(tool) || hoversFace(tool)) || toolHasArmedGesture(tool)) return
        reResolveAtHeldPointer()
      })
    }

    // Touched-hint for a single transformed/committed node: objects and
    // instances get a targeted refresh; groups (many leaves, possibly nested
    // instances) and sketches (also the Option-copy of either) fall back to
    // the full rebuild by returning undefined.
    /** Merged refresh hints for a tool commit — undefined (full refresh)
     * as soon as any node is a group/sketch. In a large model a group names
     * its leaves instead. */
    function touchedForNodes(nodes: NodeRef[]): RefreshTouched | undefined {
      const objectIds: bigint[] = []
      const instanceIds: bigint[] = []
      for (const node of nodes) {
        if (node.kind === 'object') objectIds.push(node.id)
        else if (node.kind === 'instance') instanceIds.push(node.id)
        else if (node.kind === 'group' && sceneRenderer.isLargeModel()) {
          const leaves = collectLeafIds(node, (id) => wasmScene.group_members(id).map(nodeRefFromJs))
          for (const id of leaves.objectIds) objectIds.push(id)
          for (const id of leaves.instanceIds) instanceIds.push(id)
        } else return undefined
      }
      return { objectIds, instanceIds }
    }

    // Drafting alone (ViewportApi.refreshSketches): what hides with a tag
    // or a hidden group changes without the solids changing. Guides hide
    // with their tags too, so their overlay follows.
    function refreshSketches(): void {
      sceneRenderer.refreshAllSketches()
      sceneRenderer.refreshGuides()
      scheduleRender()
    }

    // Re-tessellate after a harness-driven kernel mutation (ViewportApi.refreshScene).
    function refreshScene(): void {
      handleSceneRefresh()
      sceneRenderer.refreshAllSketches()
      // Harness mutations can also add/remove construction guides
      // (addGuideLine/addGuidePoint/deleteGuide); keep their overlay faithful
      // too (annotations are covered inside handleSceneRefresh itself).
      sceneRenderer.refreshGuides()
      followKernelSectionPlane()
    }

    /** A history step sent through the API moves the kernel's section plane
     *  without passing `stepHistory`, and the next section change here would
     *  write the old place back. Such a step only moves a plane, never adds or
     *  removes one, so this acts only when both sides hold one. */
    function followKernelSectionPlane(): void {
      const held = sectionManager.current
      const json = wasmSceneRef.current.section_plane_json()
      if (held === null || json === undefined) return
      const plane = parseSectionJson(JSON.parse(json))
      if (plane === null || plane === undefined) return
      const same = plane.active === held.active
        && plane.origin.every((x, i) => Math.abs(x - held.origin[i]) <= 1e-9)
        && plane.normal.every((x, i) => Math.abs(x - held.normal[i]) <= 1e-9)
      if (!same) setSectionPlane(plane)
    }

    // Apply a committed palette-opacity edit in place (ViewportApi.
    // syncMaterialOpacity) — no re-tessellation; alpha lives on the
    // already-built THREE materials.
    function setHealthOverlay(overlay: HealthOverlay | null): void {
      sceneRenderer.setHealthOverlay(overlay)
      scheduleRender()
    }

    /** The palette's live state on the built materials. A change of shader
     *  rebuilds the faces, so what holds the old ones is redone, as for the
     *  Realistic materials toggle. */
    function syncPalette(): void {
      if (!sceneRenderer.syncPaletteOpacity()) return
      siblingPreview.invalidate()
      refreshAcquireHover(undefined, true)
    }

    function syncMaterialOpacity(): void {
      syncPalette()
      onDocumentChangedRef.current?.()
      scheduleRender()
    }

    function handleToast(message: string, code?: string): void {
      onToastRef.current?.(message, code)
    }

    // A draft that formed a solid selects its Object, as an extrusion does
    // (wireframe faces §5): refresh it into the scene, then select it.
    setDraftSolidSelector((objectId) => {
      handleSceneRefresh({ objectIds: [objectId] })
      onSelectRef.current?.({ kind: 'object', id: objectId }, 'replace')
    })

    // Imperative command surface for the parent. Editing INSIDE a component
    // instance's own definition (component-edit-parity.md phase A2) routes
    // through `boolean_in_component` instead of the world `boolean_nodes` —
    // both operands are definition members, replaced in place within that
    // SAME definition. A definition member is never itself a component
    // instance, so the auto-explode retry below does not apply on this path.
    // At the world level (`editCtx.kind !== 'instance'`), all the wasm calls
    // and undo-step accounting for the auto-explode-instance-operand retry
    // (playtest finding 4) live in the pure, module-level `runBooleanCore`
    // (above `Viewport` in this file) — this wrapper only turns its outcome
    // into the side effects real usage needs (scene refresh, selection,
    // toast), which is exactly the part testing the accounting itself
    // doesn't need to exercise.
    function runBoolean(op: number, nodes: NodeRef[], scope: 'all' | 'one' = 'all'): NodeRef | null | 'mutated-failed' {
      // Smooth operands combine through their cages: say so before the cut.
      if (operandsHaveSmooth(wasmScene, nodes)) handleToast(SMOOTH_BOOLEAN_NOTE)
      const editCtx = computeEditContext(wasmScene, activeContextRef.current)
      if (editCtx.kind === 'instance') {
        let result: NodeRef
        try {
          result = { kind: 'object', id: wasmScene.boolean_in_component_many(editCtx.component, op, BigUint64Array.from(nodes.map((n) => n.id))) }
        } catch (err) {
          const code = parseKernelErrorCode(err)
          const rawMsg = err instanceof Error ? err.message : String(err)
          handleToast(kernelErrorMessage(code ?? 'Unknown', rawMsg), code ?? undefined)
          return null
        }
        handleSceneRefresh()
        sceneRenderer.refreshAllSketches()
        sceneRenderer.refreshGuides()
        onSelectRef.current?.(result, 'replace')
        scheduleRender()
        return result
      }

      // A placement (a copy of a linked set, or a component) is never split
      // silently: Subtract cuts through its shared shape, and Union or
      // Intersect unlink it first and say so.
      const route = routeBooleanMany(op, nodes, (id) => wasmScene.is_linked(id))
      if (route === 'refuse-cutter') {
        handleToast(cutOneSolidAtATime())
        return null
      }
      if (route === 'through-placement') {
        try {
          const [host, ...cutters] = nodes
          if (cutters.length === 1) {
            subtractThroughPlacement(wasmScene, host.id, cutters[0].id, scope)
          } else {
            // Several cutters: one undo step; "Only this one" unlinks the host
            // with the first cut.
            const label = scope === 'one' ? unlinkedLabel(opLabel(OP_SUBTRACT)) : opLabel(OP_SUBTRACT)
            inHistoryBracket(wasmScene, label, () => {
              cutters.forEach((c, i) => subtractThroughPlacement(wasmScene, host.id, c.id, i === 0 ? scope : 'all'))
            })
          }
        } catch (err) {
          const code = parseKernelErrorCode(err)
          const rawMsg = err instanceof Error ? err.message : String(err)
          // A rolled-back "Only this one" may have passed through other states.
          handleSceneRefresh()
          sceneRenderer.refreshAllSketches()
          handleToast(kernelErrorMessage(code ?? 'Unknown', rawMsg), code ?? undefined)
          scheduleRender()
          return null
        }
        handleSceneRefresh()
        sceneRenderer.refreshAllSketches()
        sceneRenderer.refreshGuides()
        onSelectRef.current?.(nodes[0], 'replace')
        scheduleRender()
        if (scope === 'one') handleToast(cutOnlyThisOne())
        return nodes[0]
      }
      if (route === 'unlink-and-join') {
        const joined = booleanUnlinkingPlacements(wasmScene, op, nodes[0], nodes[1], ...nodes.slice(2))
        // The bracket may have run and rolled back; re-pull what is rendered.
        handleSceneRefresh()
        sceneRenderer.refreshAllSketches()
        sceneRenderer.refreshGuides()
        scheduleRender()
        if (joined.kind === 'refused') {
          handleToast(joined.message, joined.code)
          return null
        }
        onSelectRef.current?.(joined.node, 'replace')
        if (joined.unlinked > 0) handleToast(unlinkedToJoin(joined.unlinked))
        return joined.node
      }

      const outcome = runBooleanCore(wasmScene, op, nodes)

      if (outcome.kind === 'refused') {
        if (outcome.rolledBack) {
          // The document is back where it started, but the scene passed
          // through the exploded state on the way; re-pull what is rendered
          // so nothing stale from that detour survives.
          handleSceneRefresh()
          sceneRenderer.refreshAllSketches()
          sceneRenderer.refreshGuides()
          scheduleRender()
        }
        handleToast(outcome.message, outcome.code)
        return null
      }

      if (outcome.kind === 'mutated-failed') {
        // The auto-explode already committed real mutations — the document
        // now holds whatever survived (exploded pieces for whichever
        // operand(s) finished, or the still-present-but-now-unique instance
        // for one that didn't — delta-review finding 1). Refresh everything
        // the success path below refreshes, push the settled nodes up as
        // the new selection (so the outliner and viewport match the
        // document instead of any stale reference), and toast an honest
        // recovery hint naming what committed, what failed, and exactly how
        // many undos restore the pre-explode state (finding 2). The caller
        // (App's handleBoolean) must treat this like a committed mutation —
        // bump its revision counter — even though there is no single result
        // node to select.
        handleSceneRefresh()
        sceneRenderer.refreshAllSketches()
        sceneRenderer.refreshGuides()
        onSelectManyRef.current?.(outcome.settledNodes, 'replace')
        scheduleRender()
        const steps = outcome.committedSteps
        const reason = outcome.message
        const instances = nodes.filter((n) => n.kind === 'instance').length
        const toast = outcome.retryFailed
          ? instances > 1
            ? plural(steps, {
                one: `Components exploded to solids, but the boolean then failed: ${reason} — undo once to restore it.`,
                other: `Components exploded to solids, but the boolean then failed: ${reason} — undo # times to restore it.`,
              })
            : plural(steps, {
                one: `Component exploded to solids, but the boolean then failed: ${reason} — undo once to restore it.`,
                other: `Component exploded to solids, but the boolean then failed: ${reason} — undo # times to restore it.`,
              })
          : outcome.otherOperandExploded
            ? instances > 2
              ? plural(steps, {
                  one: `One component could not be fully exploded for the boolean (the ones before it were, and are left exploded): ${reason} — undo once to restore it.`,
                  other: `One component could not be fully exploded for the boolean (the ones before it were, and are left exploded): ${reason} — undo # times to restore it.`,
                })
              : plural(steps, {
                  one: `One component could not be fully exploded for the boolean (the other was, and is left exploded): ${reason} — undo once to restore it.`,
                  other: `One component could not be fully exploded for the boolean (the other was, and is left exploded): ${reason} — undo # times to restore it.`,
                })
            : plural(steps, {
                one: `Component could not be fully exploded for the boolean: ${reason} — undo once to restore it.`,
                other: `Component could not be fully exploded for the boolean: ${reason} — undo # times to restore it.`,
              })
        handleToast(toast, outcome.code)
        return 'mutated-failed'
      }

      handleSceneRefresh()
      sceneRenderer.refreshAllSketches()
      sceneRenderer.refreshGuides()
      onSelectRef.current?.(outcome.node, 'replace')
      scheduleRender()
      // Plain solids that come back as a group never all overlapped (a group
      // operand's own separate members leave pieces for another reason).
      if (op === 0 && nodes.every((n) => n.kind === 'object') && outcome.node.kind === 'group') {
        handleToast(unionPiecesNote(nodes.length))
      }
      if (outcome.autoExploded) {
        handleToast(
          nodes.filter((n) => n.kind === 'instance').length > 1
            ? t`Components exploded to solids for the boolean.`
            : t`Component exploded to solids for the boolean.`,
        )
      }
      return outcome.node
    }

    function operandTriangles(nodes: NodeRef[]): number {
      return countOperandTriangles(
        nodes,
        (id) => wasmScene.group_members(id).map(nodeRefFromJs),
        (id) => {
          let total = 0
          sceneRenderer.getObjectGroup(id)?.traverse((o) => {
            const g = (o as THREE.Mesh).isMesh ? (o as THREE.Mesh).geometry : null
            if (g === null) return
            total += (g.index?.count ?? g.getAttribute('position')?.count ?? 0) / 3
          })
          return total
        },
      )
    }

    function runGroup(nodes: NodeRef[]): bigint | null {
      if (nodes.length === 0) return null
      // Id-space boundary: only nodes with a kernel NodeId may cross into
      // group_nodes' kind/id arrays. A sketch-scoped ref refuses here with a
      // typed toast — its id lives in a different slotmap, and slotmaps reuse
      // bit patterns, so collapsing it to kind 0 could silently mutate an
      // unrelated live object (see structuralSelection in treeModel.ts).
      const sel = structuralSelection(nodes)
      if (sel === null) {
        // oxlint-disable-next-line lingui/no-unlocalized-strings -- kernel error code, not copy
        handleToast(kernelErrorMessage('InvalidSelection', ''), 'InvalidSelection')
        return null
      }
      try {
        const groupId = wasmScene.group_nodes(sel.kinds, sel.ids)
        handleSceneRefresh()
        return groupId
      } catch (err) {
        const code = parseKernelErrorCode(err)
        const rawMsg = err instanceof Error ? err.message : String(err)
        handleToast(kernelErrorMessage(code ?? 'Unknown', rawMsg), code ?? undefined)
        return null
      }
    }

    function runUngroup(groupIds: bigint[]): void {
      try {
        ungroupGroups(wasmScene, groupIds)
        handleSceneRefresh()
        // What a group hides or shows (the lines inside its components) changes
        // with its structure, not with any solid.
        sceneRenderer.refreshAllSketches()
      } catch (err) {
        const code = parseKernelErrorCode(err)
        const rawMsg = err instanceof Error ? err.message : String(err)
        handleToast(kernelErrorMessage(code ?? 'Unknown', rawMsg), code ?? undefined)
      }
    }

    function runReparent(nodes: NodeRef[], group: bigint | undefined): boolean {
      if (nodes.length === 0) return false
      // Same id-space boundary as runGroup: only nodes with a kernel NodeId
      // may cross into reparent_nodes' kind/id arrays.
      const sel = structuralSelection(nodes)
      if (sel === null) {
        // oxlint-disable-next-line lingui/no-unlocalized-strings -- kernel error code, not copy
        handleToast(kernelErrorMessage('InvalidSelection', ''), 'InvalidSelection')
        return false
      }
      try {
        wasmScene.reparent_nodes(sel.kinds, sel.ids, group)
        handleSceneRefresh()
        return true
      } catch (err) {
        const code = parseKernelErrorCode(err)
        const rawMsg = err instanceof Error ? err.message : String(err)
        handleToast(kernelErrorMessage(code ?? 'Unknown', rawMsg), code ?? undefined)
        return false
      }
    }

    /**
     * Quietly close the active tool's post-commit windows, if any: Move's/
     * Rotate's armed ×N / /N array-copy window, and Tape Measure's idle
     * retroactive-rescale recall (tape-measure-rework part 2). Explicit
     * document commands — delete, undo, redo — are deliberate and must
     * execute, but they end either kind of refinement: without this, the
     * array window's keyboard capture outlives it (Delete silently no-ops,
     * bare-letter tool shortcuts feed a stale VCB buffer until Esc), and a
     * post-mutation recall would keep offering to resize the model against
     * world points that may no longer describe anything real. Only the
     * ambiguous bare Delete/Backspace KEYSTROKE stays guarded upstream by
     * capturingInput — see MoveTool/RotateTool's capturingInput / disarmArray.
     */
    function disarmActivePostCommitWindow(): void {
      const activeTool = toolController.activeTool
      if ('disarmArray' in activeTool) {
        (activeTool as { disarmArray(): void }).disarmArray()
      }
      if ('forgetRecall' in activeTool) {
        (activeTool as { forgetRecall(): void }).forgetRecall()
      }
      if (activeTool.endRetype !== undefined) {
        activeTool.endRetype()
      } else if ('disarmRetype' in activeTool) {
        (activeTool as { disarmRetype(): void }).disarmRetype()
      }
    }

    function runDelete(nodes: NodeRef[], guides: readonly bigint[] = [], annotations: readonly bigint[] = [], options?: { cut?: boolean }): void {
      // What a drag in hand pressed on may be about to go.
      abortDragMove()
      _cancelAnnotationDrag()
      if (nodes.length === 0 && guides.length === 0 && annotations.length === 0) return
      // A lone guide or annotation deletes through its own call, whose Undo
      // step is named by its kind ("Delete guide", "Delete dimension"),
      // whichever command or tool sent it.
      if (options?.cut !== true && nodes.length === 0) {
        if (guides.length === 1 && annotations.length === 0) {
          runDeleteGuide(guides[0])
          return
        }
        if (guides.length === 0 && annotations.length === 1) {
          runDeleteAnnotation(annotations[0])
          return
        }
      }
      // A delete that touches more than one store (drafts per plane context,
      // an emptied sketch husk, the world node delete) records several
      // history entries; one bracket makes the whole delete — and so a Cut —
      // ONE Undo step. A lone node delete is already one atomic entry. Any
      // guide or annotation in the delete keeps the bracket, so the step is
      // always named here, in the user's language, never by the kernel's
      // English compound label.
      // A Cut keeps the bracket too: its kernel call is the batch one.
      const cut = options?.cut === true
      const single = !cut && nodes.length === 1 && guides.length === 0 && annotations.length === 0 &&
        !isDraftKind(nodes[0].kind) && nodes[0].kind !== 'sketch'
      const label = deleteStepLabel([
        ...nodes,
        ...guides.map((id) => ({ kind: 'guide' as const, id })),
        ...annotations.map((id) => ({ kind: 'annotation' as const, id })),
      ])
      inHistoryBracket(wasmScene, label, () => runDeleteSteps(nodes, guides, annotations, cut), !single)
    }

    function runDeleteSteps(nodes: NodeRef[], guides: readonly bigint[] = [], annotations: readonly bigint[] = [], cut = false): void {
      // An explicit delete is deliberate and executes — but first disarm the
      // array window so no hot state points at the deleted copies.
      disarmActivePostCommitWindow()
      // kind: 0=object, 1=group, 2=instance; 'sketch' has no NodeId — its own
      // dedicated delete_sketch call, mirroring delete_guide's shape.
      //
      // Sketch-edge deletes run FIRST, and an edge whose whole sketch is
      // also selected is skipped — the sketch delete covers it, and deleting
      // the sketch first would strand the edge's handle in a kernel error.
      const deletedSketches = new Set(
        nodes.filter((n) => n.kind === 'sketch').map((n) => n.id),
      )
      const ordered = nodes.filter((n) => !isDraftKind(n.kind))
      // Editing INSIDE a component instance's own definition (component-
      // edit-parity.md phase A2): every 'object' node in this delete routes
      // through `delete_def_member` instead — see the loop below.
      const editCtx = computeEditContext(wasmScene, activeContextRef.current)
      const activeComponent = editCtx.kind === 'instance' ? editCtx.component : null
      // A solid picked from outside the component is not one of its members.
      const activeMembers = new Set(
        activeComponent === null ? [] : wasmScene.component_member_objects(activeComponent),
      )
      // Remove an emptied sketch husk (its own undo step). Guarded on
      // sketch_ids: a sketch already removed (e.g. wholly consumed by an
      // extrusion) must not be tombstoned twice.
      const dropHusk = (sketch: bigint): void => {
        const stillListed =
          Array.from(wasmScene.sketch_ids()).includes(sketch) ||
          (
            activeComponent !== null &&
            Array.from(wasmScene.component_member_sketches(activeComponent)).includes(sketch)
          )
        if (stillListed && wasmScene.sketch_lines(sketch).length === 0) {
          wasmScene.delete_sketch(sketch)
        }
      }
      // Drawn things (lines, curves, shapes on a face or over the void) delete
      // through the drafting engine: ONE draft per plane context erases every
      // selected unit's edges, whatever store each lives in — a shape erased
      // from a face dissolves back into it, a free shape leaves the ground.
      // An object also in this delete covers the drawing on it (the node
      // delete takes it along), and a whole sketch also selected covers its
      // free edges — a draft first would only churn.
      const { draftEdgeKeys, huskCandidates } = draftEdgesToErase(wasmScene, nodes, deletedSketches)
      for (const [ctx, keys] of draftEdgeKeys) {
        try {
          runDraft(wasmScene, { kind: 'ctx', ctx }, t`Delete`, (d) => {
            wasmScene.draft_remove_edges(d, keysToArray([...keys]))
          })
        } catch (err) {
          const code = parseKernelErrorCode(err)
          const rawMsg = err instanceof Error ? err.message : String(err)
          handleToast(kernelErrorMessage(code ?? 'Unknown', rawMsg), code ?? undefined)
        }
      }
      for (const sketch of huskCandidates) {
        try {
          dropHusk(sketch)
        } catch (err) {
          const code = parseKernelErrorCode(err)
          const rawMsg = err instanceof Error ? err.message : String(err)
          handleToast(kernelErrorMessage(code ?? 'Unknown', rawMsg), code ?? undefined)
        }
      }
      // World node deletes (object/group/instance, NOT a definition member
      // edited in-place) are collected here and issued as ONE
      // `delete_selection` call after the loop, so a multi-node Delete/Cut
      // lands as a single undo entry instead of N (adversarial review
      // finding 3) — sketch sub-entity/def-member deletes stay per-node
      // above, since `delete_selection` only takes world NodeIds.
      const worldDeleteKinds: number[] = []
      const worldDeleteIds: bigint[] = []
      // A definition cannot lose its last member. When every member goes,
      // with no drawing of the component left, its placements go instead.
      const emptied = activeComponent !== null && placementsOfEmptied(wasmScene, activeComponent, ordered)
      for (const n of ordered) {
        try {
          if (n.kind === 'sketch') {
            wasmScene.delete_sketch(n.id)
          } else if (n.kind === 'object' && activeComponent !== null && activeMembers.has(n.id)) {
            if (emptied !== false) continue
            // Editing INSIDE a component instance's own definition (component-
            // edit-parity.md phase A2): an 'object' node here is a definition
            // member — `delete_def_member` splices it out of the definition
            // (undo restores it) instead of the world `delete_node`, and
            // refuses typed (`LastDefinitionMember`) rather than delete a
            // definition's only member out from under every instance.
            wasmScene.delete_def_member(activeComponent, n.id)
          } else {
            const kind = n.kind === 'group' ? 1 : n.kind === 'instance' ? 2 : 0
            worldDeleteKinds.push(kind)
            worldDeleteIds.push(n.id)
          }
        } catch (err) {
          const code = parseKernelErrorCode(err)
          const rawMsg = err instanceof Error ? err.message : String(err)
          handleToast(kernelErrorMessage(code ?? 'Unknown', rawMsg), code ?? undefined)
        }
      }
      for (const id of emptied || []) {
        worldDeleteKinds.push(2)
        worldDeleteIds.push(id)
      }
      // The selection's guides and annotations go in the same call as its
      // world nodes: nodes first, so an annotation anchored to a deleted
      // node detaches before it goes and comes back attached on Undo.
      if (worldDeleteKinds.length > 0 || guides.length > 0 || annotations.length > 0) {
        try {
          if (cut) {
            // Cut keeps a linked set's last copy a placement (a paste
            // rejoins the set); Delete makes it plain. A Cut carries nodes
            // only.
            wasmScene.cut_selection(
              new Uint8Array(worldDeleteKinds),
              new BigUint64Array(worldDeleteIds),
            )
          } else if (worldDeleteKinds.length === 1 && guides.length === 0 && annotations.length === 0) {
            // A lone node goes through its own call, whose Undo step the
            // app names by its kind and name ("Delete object", "Delete
            // 'Roof'"); the batch call's label is the kernel's English.
            wasmScene.delete_node(worldDeleteKinds[0], worldDeleteIds[0])
          } else if (guides.length === 0 && annotations.length === 0) {
            wasmScene.delete_selection(
              new Uint8Array(worldDeleteKinds),
              new BigUint64Array(worldDeleteIds),
            )
          } else {
            wasmScene.delete_mixed_selection(
              new Uint8Array(worldDeleteKinds),
              new BigUint64Array(worldDeleteIds),
              new BigUint64Array(guides),
              new BigUint64Array(annotations),
            )
          }
        } catch (err) {
          const code = parseKernelErrorCode(err)
          const rawMsg = err instanceof Error ? err.message : String(err)
          handleToast(kernelErrorMessage(code ?? 'Unknown', rawMsg), code ?? undefined)
        }
      }
      // World nodes that went are found by comparing what is drawn with what
      // lives; in a large model that spares rebuilding all the rest. A draft,
      // a sketch (an object may carry it) or a definition's member changed
      // something that stays, unnamed here.
      const onlyWorldNodes = draftEdgeKeys.size === 0 && activeComponent === null && sessionStackRef.current.length === 0 &&
        ordered.every((n) => n.kind !== 'sketch')
      handleSceneRefresh(onlyWorldNodes && sceneRenderer.isLargeModel() ? {} : undefined)
      sceneRenderer.refreshAllSketches()
      sceneRenderer.refreshGuides()
    }

    function runMakeComponent(nodes: NodeRef[]): bigint | null {
      if (nodes.length === 0) return null
      // Same id-space boundary as runGroup: a sketch-scoped ref must never
      // collapse into make_component's node-id arrays (typed refusal, never a
      // kind-0 fallback that could alias an unrelated live object).
      const sel = structuralSelection(nodes)
      if (sel === null) {
        // oxlint-disable-next-line lingui/no-unlocalized-strings -- kernel error code, not copy
        handleToast(kernelErrorMessage('InvalidSelection', ''), 'InvalidSelection')
        return null
      }
      try {
        const instanceId = wasmScene.make_component(sel.kinds, sel.ids)
        handleSceneRefresh()
        // Drawing on the folded objects moves into the definition (see
        // runExplodeInstance).
        sceneRenderer.refreshAllSketches()
        return instanceId
      } catch (err) {
        const code = parseKernelErrorCode(err)
        const rawMsg = err instanceof Error ? err.message : String(err)
        handleToast(kernelErrorMessage(code ?? 'Unknown', rawMsg), code ?? undefined)
        return null
      }
    }

    function runPlaceInstance(instanceId: bigint): bigint | null {
      // Place at a small offset from the original — user can Move it.
      const OFFSET = 0.5
      try {
        const newInstanceId = placeCopyBeside(wasmScene, instanceId, OFFSET)
        if (newInstanceId === null) return null
        handleSceneRefresh()
        return newInstanceId
      } catch (err) {
        const code = parseKernelErrorCode(err)
        const rawMsg = err instanceof Error ? err.message : String(err)
        handleToast(kernelErrorMessage(code ?? 'Unknown', rawMsg), code ?? undefined)
        return null
      }
    }

    function runExplodeInstance(instanceIds: bigint[]): bigint[] | null {
      try {
        const objectIds = explodeInstances(wasmScene, instanceIds)
        handleSceneRefresh()
        // The definition's drawing is copied out as world sketches while the
        // instance hides. `handleSceneRefresh` redraws only what instances
        // draw, so redraw the world sketches too, or the drawing is gone from
        // view until the next drawing change. The same holds wherever drawing
        // moves between a definition and the world: Make Component and a
        // component session's open and close.
        sceneRenderer.refreshAllSketches()
        return objectIds
      } catch (err) {
        const code = parseKernelErrorCode(err)
        const rawMsg = err instanceof Error ? err.message : String(err)
        handleToast(kernelErrorMessage(code ?? 'Unknown', rawMsg), code ?? undefined)
        return null
      }
    }

    function runFlipAlong(nodes: NodeRef[], axis: 0 | 1 | 2): NodeRef[] | null {
      const ctx = computeEditContext(wasmScene, activeContextRef.current)
      const activeInstance = ctx.kind === 'instance' ? ctx.id : null
      try {
        // The selected guides mirror with the nodes, as in the Flip tool.
        const flipped = flipAlongAxis(wasmScene, nodes, axis, activeInstance, selectedGuidesRef.current)
        if (flipped === null) {
          handleToast(t`Nothing to flip`)
          return null
        }
        handleSceneRefresh(touchedForNodes(flipped.nodes))
        sceneRenderer.refreshAllSketches()
        selectLanded(flipped.nodes, flipped.guides)
        scheduleRender()
        return flipped.nodes
      } catch (err) {
        const code = parseKernelErrorCode(err)
        const rawMsg = err instanceof Error ? err.message : String(err)
        handleToast(kernelErrorMessage(code ?? 'Unknown', rawMsg), code ?? undefined)
        return null
      }
    }

    function runMakeUnique(instanceId: bigint): bigint | null {
      try {
        const _componentId = wasmScene.make_unique(instanceId)
        handleSceneRefresh()
        return instanceId
      } catch (err) {
        const code = parseKernelErrorCode(err)
        const rawMsg = err instanceof Error ? err.message : String(err)
        handleToast(kernelErrorMessage(code ?? 'Unknown', rawMsg), code ?? undefined)
        return null
      }
    }

    // ------------------------------------------------------- session stack
    // Open/close a session frame: a COMPONENT frame bakes an instance's
    // definition members into world-owned geometry (same ObjectIds — a
    // move, not a copy); a GROUP frame applies the ungroup posture (direct
    // members surface to the world top level, the group hides) — either way
    // the ordinary, unmodified tool set edits the exposed geometry; closing
    // folds everything back (docs/design/group-session.md). The kernel
    // enforces a component frame is always innermost, so nesting is
    // group→group→…→optionally one component at the very end.
    // `sessionStackRef`/`sessionScopeKeysRef`/`explodeSessionObjectIdsRef`/
    // `sessionInstanceIdsRef` are this component's own belief about session
    // state, resynced from the kernel's own answer by `refreshSessionScope`
    // — called from every point session state can change (open, close,
    // every commit while a session is open, and `applyHistoryChange`, the
    // undo/redo choke point) — so a session boundary crossed by undo/redo
    // is reconciled rather than assumed.

    /** Display label for a COMPONENT frame ("Editing <name>" / breadcrumb):
     *  instance name, falling back to its definition's name, falling back to
     *  a positional placeholder — the same preference `resolveLabel` (the
     *  Outliner's own label resolver) applies, at index 0 since a transient
     *  status chip has no outliner position to match. */
    /** A linked copy's label, captured just before its session opens: the
     *  session hides the placement, so afterwards nothing can tell it was a
     *  linked copy rather than a component. */
    const linkedSessionLabels = new Map<bigint, string>()
    function rememberLinkedSessionLabel(instanceId: bigint): void {
      if (wasmScene.is_linked(instanceId)) {
        linkedSessionLabels.set(instanceId, placementLabel(wasmScene, instanceId, 0))
      } else {
        linkedSessionLabels.delete(instanceId)
      }
    }

    function componentSessionLabel(instanceId: bigint): string {
      const remembered = linkedSessionLabels.get(instanceId)
      if (remembered !== undefined) return remembered
      // Resolve the definition through the SESSION, not the instance: the
      // entered instance is hidden for the session's duration, so
      // `instance_def(instanceId)` answers undefined and the label fell
      // back to the positional "Component 1" even for a named definition
      // (playtest finding).
      const component = wasmScene.explode_session_component()
      const defName = component !== undefined ? wasmScene.component_name(component) : undefined
      return resolveLabel(wasmScene.instance_name(instanceId), defName, 'instance', 0)
    }

    /** Whether two labeled session-stack arrays are the same (identity +
     *  label at every position) — dedupes the `onSessionChange` push the
     *  same way the old single-session `lastPushedSessionRef` compare did. */
    function sameSessionStack(
      a: { node: NodeRef; label: string }[],
      b: { node: NodeRef; label: string }[],
    ): boolean {
      if (a.length !== b.length) return false
      return a.every((f, i) => nodeEq(f.node, b[i].node) && f.label === b[i].label)
    }

    /** Whether two RAW session stacks (no labels) name the SAME sequence of
     *  frames — `refreshSessionScope`'s rescale-recall invalidation
     *  (finding 6) fires whenever this is false: a genuine open/close/
     *  undo-redo boundary crossed, as opposed to a same-identity refresh
     *  (a mid-session fold-in growing the innermost frame's scope). */
    function sameSessionStackNodes(a: NodeRef[], b: NodeRef[]): boolean {
      if (a.length !== b.length) return false
      return a.every((n, i) => nodeEq(n, b[i]))
    }

    /** Re-derive the whole session-stack belief from the kernel's own answer
     *  and push both the isolation dimming and the parent-facing stack
     *  callback — the ONE place that keeps all of it in lockstep, called
     *  from every point session state can change (open, close, undo/redo
     *  resync, and every commit while a session is open — a mid-session
     *  fold-in grows the innermost group frame's scope without any
     *  open/close boundary). Isolation dimming reuses the exact mechanism
     *  the K1/K2 editing contexts already use
     *  (`SceneRenderer.setActiveContext`); an object context can now sit ON
     *  TOP of an open session (design: object pushes are allowed while a
     *  session is open), so this only writes to the renderer when
     *  `activeContext` is currently empty — otherwise the
     *  `[activeContext, activeLitSet]` effect below is the sole writer, and
     *  stomping its narrower (object-scoped) isolation here would undo the
     *  drill-down. */
    /** The live session-scope object/instance/sketch id sets Tape Measure's
     *  scoped-rescale arm gate needs (finding 6, group-session.md) — `null`
     *  when no session is open. The sketch ids are the frame's drawing as
     *  `rescale_session` scales it, for a group and a component alike. */
    function sessionScopeForTapeMeasure(): SessionScopeIds | null {
      const innermost = sessionStackRef.current[sessionStackRef.current.length - 1]
      if (innermost === undefined) return null
      const sketchIds = new Set(Array.from(wasmScene.session_frame_sketches()))
      return {
        objectIds: explodeSessionObjectIdsRef.current ?? new Set<bigint>(),
        instanceIds: sessionInstanceIdsRef.current ?? new Set<bigint>(),
        sketchIds,
      }
    }

    function refreshSessionScope(): void {
      const prevStack = sessionStackRef.current
      const stack = Array.from(wasmScene.session_stack()).map(nodeRefFromJs)
      sessionStackRef.current = stack
      const innermost = stack.length > 0 ? stack[stack.length - 1] : null
      explodeSessionInstanceRef.current = innermost?.kind === 'instance' ? innermost.id : null
      rebuildPartAxes()

      if (innermost === null) {
        sessionScopeKeysRef.current = null
        sessionDirectMembersRef.current = null
        explodeSessionObjectIdsRef.current = null
        sessionInstanceIdsRef.current = null
      } else {
        // Kernel truth for the innermost frame's live direct members, either
        // kind (finding 2, group-session.md) — `Scene.session_members()`
        // dispatches by frame type internally and is re-derived from the
        // CURRENT document on every call, correct across any undo/redo
        // re-entry into any session bracket (replaces the old GROUP-only
        // `computeGroupSessionScope` open-time-baseline diff, which went
        // stale across exactly that kind of re-entry).
        const membersJs = wasmScene.session_members()
        const directMembers = membersJs !== undefined ? Array.from(membersJs).map(nodeRefFromJs) : []
        const { objectIds, instanceIds } = flattenSessionScope(wasmScene, directMembers)
        sessionDirectMembersRef.current = directMembers
        sessionScopeKeysRef.current = new Set(directMembers.map(nodeKey))
        explodeSessionObjectIdsRef.current = objectIds
        sessionInstanceIdsRef.current = instanceIds
      }

      if (activeContextRef.current.length === 0) {
        pushActiveScope(sceneRenderer, wasmScene, explodeSessionObjectIdsRef.current, sessionInstanceIdsRef.current, true)
      }

      // Tape Measure scoped-rescale gating (finding 6): push the fresh
      // scope to the active tool on every refresh, if it's Tape Measure — a
      // mid-session fold-in (new geometry drawn/booleaned/grouped into the
      // open session) must read as in-scope immediately, not just at
      // open/close. A genuine stack IDENTITY change (open, close, or an
      // undo/redo boundary crossed — not a same-frame member-set change)
      // additionally drops the tool's rescale recall memory: a recalled
      // measurement's saved world points can otherwise arm a scoped resize
      // whose anchor belonged to a session that is no longer (or not yet)
      // the one now open.
      if (toolController.activeTool instanceof TapeMeasureTool) {
        const tapeMeasure = toolController.activeTool
        tapeMeasure.setSessionScope(sessionScopeForTapeMeasure())
        if (!sameSessionStackNodes(prevStack, stack)) tapeMeasure.forgetRecall()
      }

      // 3D Text cannot be placed while a component is open (the menu greys
      // it), so a placement armed earlier ends here.
      if (stack[stack.length - 1]?.kind === 'instance' && toolController.activeTool instanceof TextPlaceTool) {
        toolController.activeTool.end()
      }

      const labeled = stack.map((node) => ({
        node,
        label: node.kind === 'instance'
          ? componentSessionLabel(node.id)
          : groupSessionInfoRef.current.get(node.id)?.label ?? resolveLabel(undefined, undefined, 'group', groupTreeIndex(node.id)),
      }))
      if (!sameSessionStack(lastPushedSessionRef.current, labeled)) {
        lastPushedSessionRef.current = labeled
        onSessionChangeRef.current?.(labeled)
      }
      // The scope just pushed decides what Hide Rest of Model hides.
      updateHideRest()
    }

    /** Open a COMPONENT session on `instanceId`. Returns whether it
     *  succeeded (a toast already reported a typed refusal). Exposed on
     *  `ViewportApi` for direct callers (the test harness); the dblclick
     *  gesture goes through `openExplodeSessionOrFallback` below instead,
     *  since IT needs to distinguish `ExplodeSessionPoseUnsupported` from
     *  every other refusal. */
    function runOpenExplodeSession(instanceId: bigint): boolean {
      try {
        rememberLinkedSessionLabel(instanceId)
        wasmScene.open_explode_session(instanceId)
      } catch (err) {
        const code = parseKernelErrorCode(err)
        const rawMsg = err instanceof Error ? err.message : String(err)
        handleToast(kernelErrorMessage(code ?? 'Unknown', rawMsg), code ?? undefined)
        return false
      }
      handleSceneRefresh()
      refreshSessionScope()
      // The definition's drawing is baked to world sketches (see
      // runExplodeInstance).
      sceneRenderer.refreshAllSketches()
      return true
    }

    /**
     * The double-click gesture's own open attempt: a plain double-click on a
     * component instance opens an explode session; if the kernel gates it —
     * `ExplodeSessionPoseUnsupported` (non-uniform scale or shear; a mirror opens a session) or
     * `ExplodeSessionGroupedInstance` (the entered instance itself is
     * nested in a group, which a session's bake to top-level world objects
     * cannot honor; a grouped SIBLING is fine — siblings stay live,
     * ARCHITECTURE.md 2.11) — fall back SILENTLY to the ordinary "enter
     * this instance's
     * edit context" gesture (K1/K2), which remains the editing model for
     * exactly those instances. Any other refusal surfaces as the usual
     * kernel-error toast and enters neither. Exposed on `ViewportApi` too
     * (`runOpenExplodeSessionOrFallback`) so the entry-convergence helper
     * gets the identical fallback behavior reaching a component frame
     * through the Outliner/dock instead of a direct viewport double-click.
     *
     * NESTED definitions open sessions like flat ones (the kernel surfaces
     * member groups/instances as world nodes for the session's duration —
     * drill-down stacks LIFO frames). The one remaining nested gate is the
     * K1/K2 FALLBACK: those in-context tools assume a flat member list, so
     * when the kernel refuses the session for pose/grouping reasons AND the
     * definition nests, the fallback would be silently wrong — refuse with
     * the toast instead of entering it.
     */
    function openExplodeSessionOrFallback(instanceId: bigint, fallback: NodeRef): EnterOutcome {
      const componentId = wasmScene.instance_def(instanceId)
      try {
        rememberLinkedSessionLabel(instanceId)
        wasmScene.open_explode_session(instanceId)
      } catch (err) {
        const code = parseKernelErrorCode(err)
        if (code === 'ExplodeSessionPoseUnsupported' || code === 'ExplodeSessionGroupedInstance') {
          if (componentId !== undefined && wasmScene.component_has_nested_members(componentId)) {
            // oxlint-disable-next-line lingui/no-unlocalized-strings -- kernel error code, not copy
            handleToast(kernelErrorMessage('NestedComponentInContext', ''), 'NestedComponentInContext')
            return { refused: { name: 'nested_component_in_context' } }
          }
          // No window to take the fallback entry: not a success for nothing.
          if (onEnterContextRef.current === undefined) {
            return { refused: { name: 'enter_refused', detail: { code: 'window_not_ready' } } }
          }
          onEnterContextRef.current(fallback)
          return { ok: true }
        }
        const rawMsg = err instanceof Error ? err.message : String(err)
        handleToast(kernelErrorMessage(code ?? 'Unknown', rawMsg), code ?? undefined)
        return { refused: { name: 'enter_refused', detail: { code: code ?? 'Unknown' } } }
      }
      handleSceneRefresh()
      refreshSessionScope()
      sceneRenderer.refreshAllSketches()
      return { ok: true }
    }

    function runCloseExplodeSession(): boolean {
      if (explodeSessionInstanceRef.current === null) return false
      try {
        wasmScene.close_explode_session()
      } catch (err) {
        const code = parseKernelErrorCode(err)
        const rawMsg = err instanceof Error ? err.message : String(err)
        handleToast(kernelErrorMessage(code ?? 'Unknown', rawMsg), code ?? undefined)
        return false
      }
      handleSceneRefresh()
      refreshSessionScope()
      // The session's drawing folds back into the definition: drop its
      // world lines (see runExplodeInstance).
      sceneRenderer.refreshAllSketches()
      return true
    }

    /** The group's position among its siblings, as the Outliner numbers
     *  unnamed groups ("Group 2" is the second child of its parent). */
    function groupTreeIndex(groupId: bigint): number | null {
      return treeIndexOf(
        { kind: 'group', id: groupId },
        wasmScene.top_level_nodes().map(nodeRefFromJs),
        (gid) => wasmScene.group_members(gid).map(nodeRefFromJs),
      )
    }

    /** Open a GROUP session on `groupId` — captures its display label BEFORE
     *  the kernel hides the group, since `group_name` isn't readable once it
     *  does (scope itself now comes from the kernel's own live
     *  `session_members()` inside `refreshSessionScope`, not an app-side
     *  snapshot — finding 2, group-session.md). */
    function runOpenGroupSession(groupId: bigint): EnterOutcome {
      const label = resolveLabel(wasmScene.group_name(groupId), undefined, 'group', groupTreeIndex(groupId))
      try {
        wasmScene.open_group_session(groupId)
      } catch (err) {
        const code = parseKernelErrorCode(err)
        const rawMsg = err instanceof Error ? err.message : String(err)
        handleToast(kernelErrorMessage(code ?? 'Unknown', rawMsg), code ?? undefined)
        return { refused: { name: 'enter_refused', detail: { code: code ?? 'Unknown' } } }
      }
      groupSessionInfoRef.current.set(groupId, { label })
      handleSceneRefresh()
      refreshSessionScope()
      return { ok: true }
    }

    function runCloseGroupSession(): boolean {
      const innermost = sessionStackRef.current[sessionStackRef.current.length - 1]
      if (innermost === undefined || innermost.kind !== 'group') return false
      try {
        wasmScene.close_group_session()
      } catch (err) {
        const code = parseKernelErrorCode(err)
        const rawMsg = err instanceof Error ? err.message : String(err)
        handleToast(kernelErrorMessage(code ?? 'Unknown', rawMsg), code ?? undefined)
        return false
      }
      handleSceneRefresh()
      refreshSessionScope()
      return true
    }

    /** Close the INNERMOST open session frame regardless of kind — the
     *  Escape / double-click-outside gesture (one frame per gesture) and
     *  the entry-convergence helper's "close below the divergence" step.
     *  Single kernel call: `close_innermost_session` dispatches to whichever
     *  specific close applies, so the recording stays replay-exact without
     *  the app re-deriving which kind is innermost itself. */
    function runCloseInnermostSession(): boolean {
      if (sessionStackRef.current.length === 0) return false
      try {
        wasmScene.close_innermost_session()
      } catch (err) {
        const code = parseKernelErrorCode(err)
        const rawMsg = err instanceof Error ? err.message : String(err)
        handleToast(kernelErrorMessage(code ?? 'Unknown', rawMsg), code ?? undefined)
        return false
      }
      handleSceneRefresh()
      refreshSessionScope()
      // A component frame's drawing folds back into its definition (see
      // runCloseExplodeSession).
      sceneRenderer.refreshAllSketches()
      return true
    }

    // The confirmation modal's Confirm/Cancel resolve into whichever
    // TapeMeasureTool instance is currently active — the overlay blocks
    // further viewport interaction while it's up, so the active tool cannot
    // change out from under it, but re-resolving through `toolController`
    // (rather than caching the instance at arm time) costs nothing and
    // degrades safely (a silent no-op) if it somehow did.
    function confirmPendingRescale(scoped: boolean, scopeLabel: string | null): void {
      const at = toolController.activeTool
      if (at instanceof TapeMeasureTool) at.confirmRescale(scoped, scopeLabel)
    }
    function cancelPendingRescale(): void {
      const at = toolController.activeTool
      if (at instanceof TapeMeasureTool) at.cancelRescale()
    }

    function notifyLoaded(): void {
      // Nor does a navigation device's pivot outlive its model.
      deviceNavigator?.reset()
      // A refused field-of-view entry belongs to the outgoing document.
      cancelFovEntry()
      // An open label editor names the outgoing document's annotation. Drop
      // the target first, so nothing the closing field does can write it.
      pendingAnnotationEdit = null
      onCloseAnnotationEditorRef.current?.()
      // Adversarial-review finding 5: a document swap can land MID-LOUPE —
      // Shop Mode's QR receive path (`ShopApp.tsx`'s `applyOpenedBytes`,
      // which calls this) resolves on a background fetch, so a finger can
      // still be holding an armed/engaged tape loupe (or its Select-tool
      // `deferredTapDrag` stand-in) when a brand-new document lands. Left
      // alone, `cancelTapeLoupe`'s own "provably restores `controls.enabled`"
      // guarantee (its own doc comment) would never run for this exit path,
      // stranding OrbitControls disabled (an `engaged` loupe suppresses it)
      // against a document that has nothing to do with the gesture anymore
      // — the same class of bug `applyOpenedBytes` already guards against
      // one layer up (clearing selection/tape-anchors/the long-press timer
      // for the OUTGOING document). `deferredTapDrag` has no "restore"
      // side effect of its own (unlike the loupe, it never touches
      // `controls.enabled`) — cleared directly rather than through a
      // dedicated cancel function for symmetry with `onPointerCancel`'s own
      // handling of the same pair.
      cancelTapeLoupe()
      deferredTapDrag = null
      // Nor may any other gesture: what it holds names the outgoing
      // document's ids.
      endDragCommit()
      abortDragMove()
      _cancelAnnotationDrag()
      // Isolation targets name the outgoing document's ids — and so does the
      // hidden base it was layered on (the app re-seeds it right after a load).
      if (isolationCtl.state() !== null) {
        baseHidden = { objects: [], instances: [] }
        clearIsolation()
      }
      // A new/loaded document replaced the Scene — any explode session the
      // PREVIOUS scene had open is meaningless against this one (`Scene.save()`
      // always serializes as-if-closed, so a freshly loaded document never
      // legitimately has one open; "New Document" discarding an open session
      // in the old one is the other way this can be reached). Same "new
      // document, clean view state" rationale as the section-plane reset
      // below — reset the belief directly rather than routing through
      // `runCloseInnermostSession` (which would try to fold state back into
      // a Scene that is already gone).
      explodeSessionInstanceRef.current = null
      sessionStackRef.current = []
      sessionScopeKeysRef.current = null
      sessionDirectMembersRef.current = null
      explodeSessionObjectIdsRef.current = null
      sessionInstanceIdsRef.current = null
      groupSessionInfoRef.current.clear()
      lastPushedSessionRef.current = []
      onSessionChangeRef.current?.([])
      // A new/loaded document replaced the Scene — any handle the active
      // tool holds is now stale. Re-selecting the same tool doesn't
      // recreate it, so reset explicitly.
      const at = toolController.activeTool
      if ('onDocumentReset' in at) {
        (at as { onDocumentReset(): void }).onDocumentReset()
      } else if (at instanceof LibraryPlaceTool) {
        // A one-shot placement ends the way Escape ends it (cancelForBusy).
        at.onKey(new KeyboardEvent('keydown', { key: 'Escape' }))
      } else {
        at.cancel()
      }
      // The reset silently rewound the tool to idle (and cleared any idle
      // plane lock) — the drawing-plane cue, if any was showing, no longer
      // applies (design §6 bullet 1).
      drawPlaneCueLayer.clear()
      faceCueLayer.clear()
      // The reset silently rewound the tool to idle — without a re-poll the
      // status bar would keep the mid-gesture hint until the next mouse move.
      reportToolHint()
      resetViewLimits()
      handleSceneRefresh()
      sceneRenderer.refreshAllSketches()
      sceneRenderer.refreshGuides()
      // A section is session view state derived from the PREVIOUS model's
      // geometry (raw coordinates, not a kernel handle) — carrying it over
      // to an unrelated freshly-loaded document would leave a confusing,
      // arbitrarily-placed cut. Not a DESIGN requirement, just the
      // obvious "new document, clean view state" behavior every other
      // session overlay already gets implicitly (guides/hidden sets key off
      // ids that simply don't exist in the new document).
      sectionManager.delete()
      sceneRenderer.setSectionPlane(null)
      onSectionChangedRef.current?.()
    }

    /**
     * Refresh policy for an undo/redo step: the kernel's DocChange names
     * exactly what the step touched, so rebuild only those scene nodes.
     * A touched group can restructure arbitrarily many leaves (visibility
     * cascades, membership), so any group falls back to the full rebuild,
     * except in a large model, where that takes seconds: there the leaves
     * the kernel names beside the group (every object whose geometry or
     * visibility may have changed) are what is rebuilt.
     * Sketch overlays refresh when a sketch OR an object changed — consumed
     * regions derive from live object footprints, so an object-only change
     * can still reshape a sketch's extrudable regions. Palette opacity is
     * live render state the kernel deliberately reports as an empty change
     * (never baked into geometry), so re-sync it unconditionally; it is a
     * cheap walk over already-built materials.
     */
    function applyHistoryChange(change: DocChangeJs): void {
      try {
        if (change.groups_touched().length > 0 && !sceneRenderer.isLargeModel()) {
          handleSceneRefresh()
        } else {
          handleSceneRefresh({
            objectIds: Array.from(change.objects_touched()),
            instanceIds: Array.from(change.instances_touched()),
            componentIds: Array.from(change.components_touched()),
          })
        }
        // A group's structure or an instance's membership changes what draws
        // (the lines inside a component hide with the group or instance
        // holding it) with no sketch or solid touched.
        if (
          change.sketches_touched().length > 0 || change.objects_touched().length > 0 ||
          change.groups_touched().length > 0 || change.instances_touched().length > 0
        ) {
          sceneRenderer.refreshAllSketches()
        }
        if (change.guides_touched().length > 0) {
          sceneRenderer.refreshGuides()
        }
      } finally {
        change.free()
      }
      syncPalette()
      // The edge caught may be one this undo or redo took away.
      referenceEdge.clear()
      // Notify the active tool its own cached descriptions of committed
      // kernel geometry may now be stale (`onHistoryChanged`, `types.ts`) —
      // this function is the single choke point both `runUndo` and
      // `runRedo` route through, so every undo/redo entry point reaches it.
      const historyChangedTool = toolController.activeTool
      if ('onHistoryChanged' in historyChangedTool) {
        (historyChangedTool as { onHistoryChanged(): void }).onHistoryChanged()
      }
      // A gesture the step ended is named in the status bar at once.
      reportToolHint()
      // Undo/redo can cross a session's open/close boundary — push/pop BOTH
      // frame kinds now (docs/design/group-session.md) — so resync the
      // WHOLE stack from the kernel's own answer rather than assuming it
      // tracks the last runOpen*/runClose* call, then push the scoping/
      // dimming/breadcrumb update the same way an explicit open/close does:
      // undoing past a close visually re-enters that frame, undoing past an
      // open exits it.
      //
      // An object context can legitimately sit on top of a session now (an
      // undo/redo that leaves the stack ITSELF unchanged must not disturb
      // it — the common case, e.g. undoing an ordinary push/pull while both
      // a group session and an object context are open). Only clear it when
      // the STACK'S OWN identity actually changed underneath it (adversarial-
      // review finding, generalized): an undo/redo that opens/closes a
      // frame invalidates whatever the object context assumed was
      // "logically inside the innermost frame" — the same "kernel wins"
      // doctrine the resync itself follows.
      const prevStack = sessionStackRef.current
      const stackNow = Array.from(wasmSceneRef.current.session_stack()).map(nodeRefFromJs)
      const stackChanged = prevStack.length !== stackNow.length ||
        prevStack.some((n, i) => !nodeEq(n, stackNow[i]))
      if (stackChanged && activeContextRef.current.length > 0) {
        onExitAllContextsRef.current?.()
      }
      refreshSessionScope()
    }

    // The shared undo/redo choke point: the Edit menu and command palette
    // (via App.handleUndo/handleRedo → ViewportApi) and this component's own
    // Cmd+Z / Cmd+Shift+Z keydown all land here, so post-history
    // reconciliation (onHistoryChanged) fires for EVERY entry point instead
    // of being duplicated per caller.
    function reportUndoRedoFailure(err: unknown): void {
      const mapped = mapUndoRedoError(err)
      if (mapped !== null) handleToast(mapped.message, mapped.code)
    }

    /** An open "resize the model?" was computed from the model as it stood:
     *  a history step ends it. */
    function dismissArmedRescale(): void {
      const at = toolController.activeTool
      if (at instanceof TapeMeasureTool) at.dismissRescale()
    }

    function runUndo(): void {
      if (wasmSceneRef.current.can_scene_undo()) {
        // As explicit as menu delete: the undo executes AND ends the armed
        // array window (the generation guard already prevented any
        // wrong-action harm; this releases the window's keyboard capture).
        dismissArmedRescale()
        disarmActivePostCommitWindow()
        // A drag in hand holds what it pressed on; the history step ends it.
        abortDragMove()
        _cancelAnnotationDrag()
        try {
          stepHistory(() => wasmSceneRef.current.scene_undo())
          onHistoryChangedRef.current?.()
        } catch (err) {
          console.warn('[Viewport] scene_undo failed:', err)
          reportUndoRedoFailure(err)
        }
      }
    }

    function runRedo(): void {
      if (wasmSceneRef.current.can_scene_redo()) {
        // Mirror runUndo — see disarmActivePostCommitWindow.
        dismissArmedRescale()
        disarmActivePostCommitWindow()
        // A drag in hand holds what it pressed on; the history step ends it.
        abortDragMove()
        _cancelAnnotationDrag()
        try {
          stepHistory(() => wasmSceneRef.current.scene_redo())
          onHistoryChangedRef.current?.()
        } catch (err) {
          console.warn('[Viewport] scene_redo failed:', err)
          reportUndoRedoFailure(err)
        }
      }
    }

    /**
     * Rescales EVERY world-length view quantity that must stay in lockstep
     * with the camera's far-clip — `near`/`far`/`minDistance`/`maxDistance`
     * (`scaleViewLimits`), the ground grid's plane footprint
     * (`InfiniteGrid.scaleAboutOrigin`), and the origin axes' half-length
     * (`axesHalfLength` + `rebuildOriginAxes`) — by the SAME `ratio`
     * (new-far / current-far, or an equivalent already-scaled-consistently
     * ratio; see the two callers below for how each derives it).
     *
     * This is the ONE place all three call sites that change `far` route
     * through (`applyRescaleToView`, `zoomExtents`, `setStandardView`), so
     * the "grid/axes stay comfortably beyond the frustum's far clip"
     * invariant holds BY CONSTRUCTION on every path that changes `far`,
     * instead of needing to be re-established ad hoc at each one
     * (delta-review Finding 1: `zoomExtents`' resync moved `far` to a fresh,
     * ground-truth value without this, permanently desyncing the grid/axes
     * from it — visibly, on any never-rescaled scene with model radius
     * greater than roughly 2.7 m, since `far` there overshoots the fixed
     * 150 m axis half-length).
     *
     * Deliberately does NOT touch the section plane — see
     * `applyRescaleToView`, the one caller that also needs to move it, for
     * why scaling it is conditional on THAT caller alone.
     *
     * A ratio of 1 is a no-op fast path (also avoids a spurious axes
     * rebuild when nothing actually changed).
     */
    function syncWorldLengthViewState(ratio: number): void {
      // A degenerate frame (a point-like visible bounding box gives fit
      // distance 0, hence ratio 0; a previously zeroed far gives Infinity)
      // must never multiply into the view state: unlike the absolute
      // assignment this ratio form replaced, a single 0 or NaN would
      // poison every later multiplicative sync unrecoverably.
      if (ratio === 1 || !Number.isFinite(ratio) || ratio <= 0) return
      const scaled = scaleViewLimits(worldLimits, ratio)
      // The dolly floor is re-derived from the scaled `far`, not scaled
      // along (it is a near-absolute floor, not a model-scale one).
      worldLimits = { ...scaled, minDistance: zoomFloorFor(scaled.far) }
      controls.minDistance = worldLimits.minDistance
      controls.maxDistance = worldLimits.maxDistance
      const { minZoom, maxZoom } = orthoZoomBounds(worldLimits.minDistance, worldLimits.maxDistance)
      controls.minZoom = minZoom
      controls.maxZoom = maxZoom
      applyClipPlanes()

      infiniteGrid.scaleAboutOrigin(ratio)
      axesHalfLength *= ratio
      rebuildOriginAxes(getResolvedTheme())
    }

    // ---- The view limits follow what is shown ----
    // The limits are sized for a meter-scale model until something re-derives
    // them. Left there, `controls.update()` pulls a farther eye in: a saved
    // view reopens elsewhere, and an orbit about a far surface leaps toward
    // it. So everything that poses the camera or moves its pivot admits the
    // distance first, and every change of what is drawn admits the model.

    /** Widen (never narrow) the view limits to admit an eye→target
     * `distance` (`viewLimitsWideningRatio`). */
    function admitViewDistance(distance: number): void {
      syncWorldLengthViewState(viewLimitsWideningRatio(worldLimits, distance))
    }

    /** `admitViewDistance` for a pose about to be applied, which may also sit
     * closer than the dolly floor that goes with large limits. */
    function admitPoseDistance(distance: number): void {
      admitViewDistance(distance)
      if (!(distance > 0 && distance < worldLimits.minDistance)) return
      worldLimits = { ...worldLimits, minDistance: distance }
      controls.minDistance = distance
    }

    /** `admitPoseDistance` for a whole camera state. A parallel view also
     * has to admit the distance a perspective camera needs to span the same
     * height, which is where a projection toggle puts the eye. */
    function admitCameraState(state: {
      projection: Projection
      fovDeg: number
      parallelHeight?: number
      eye: [number, number, number]
      target: [number, number, number]
    }): void {
      admitPoseDistance(Math.hypot(
        state.eye[0] - state.target[0],
        state.eye[1] - state.target[1],
        state.eye[2] - state.target[2],
      ))
      if (state.projection === 'parallel' && state.parallelHeight !== undefined) {
        admitViewDistance(state.parallelHeight / (2 * tanHalfFovRad(state.fovDeg)))
      }
    }

    /** Admit the visible model's framing distance. Deferred to a microtask,
     * once however many refreshes one event made, and after whatever else
     * that event does to the view. */
    function queueAdmitVisibleModel(): void {
      if (modelAdmitQueued) return
      modelAdmitQueued = true
      queueMicrotask(() => {
        modelAdmitQueued = false
        if (mutationReplayDisposed) return
        const box = visibleModelBox()
        if (box.isEmpty()) return
        const distance = controls.getDistance()
        admitViewDistance(rig.perspectiveFramingDistance(box.getBoundingSphere(new THREE.Sphere()).radius, 1.2))
        admitPoseDistance(distance)
      })
    }

    /** A new document starts from the mount-time limits, not the outgoing
     * model's; the camera stays where it is until something frames it. */
    function resetViewLimits(): void {
      const distance = controls.getDistance()
      syncWorldLengthViewState(MOUNT_LIMITS.far / worldLimits.far)
      admitPoseDistance(distance)
    }

    /** World bounds of every visible object, instance and sketch. */
    function visibleModelBox(): THREE.Box3 {
      const box = new THREE.Box3()
      expandByVisibleObject(box, sceneRenderer.objectsGroup)
      expandByVisibleObject(box, sceneRenderer.instancesGroup)
      expandByVisibleObject(box, sceneRenderer.sketchGroup)
      return box
    }

    function zoomExtents(): void {
      // An in-flight die turn would keep re-posing the camera over the framing.
      if (viewTurn !== null) cancelCameraTween()
      // Compute the world bounding box over all rendered model geometry:
      // objects, instances, AND sketches — a document that is only a drawn
      // rectangle must frame correctly too. Guides are deliberately
      // excluded: they are reference geometry, and a long construction line
      // would blow the framing out past the model it references. Hidden
      // geometry (eye/tag hides flip wrapper-group `.visible`, which
      // Box3.expandByObject ignores) is excluded too — Zoom Extents frames
      // every VISIBLE thing (learn/viewing.md), not invisible solids.
      const box = visibleModelBox()
      if (box.isEmpty()) return

      const center = new THREE.Vector3()
      box.getCenter(center)
      const size = new THREE.Vector3()
      box.getSize(size)

      // Fit the bounding sphere to the vertical FOV with a 1.2× margin.
      // `perspectiveFramingDistance` uses the rig's (persisted-across-toggle)
      // perspective fov regardless of the ACTIVE projection — both
      // projections place the camera at the same distance from the target;
      // only parallel projection additionally needs its frustum sized
      // (design §1, "Framing"), since ortho's apparent size doesn't track
      // distance at all.
      const halfDiag = box.getBoundingSphere(new THREE.Sphere()).radius
      const distance = rig.perspectiveFramingDistance(halfDiag, 1.2)

      // Re-derive the view limits from THIS fit distance (delta-review
      // Finding 1) — the scene bounding box just measured is the one piece
      // of ground truth that is never stale, unlike `minDistance`/
      // `maxDistance`/`near`/`far`, which a rescale scales but an UNDO of
      // that rescale never restores (camera/view state is intentionally
      // outside undo — see `applyRescaleToView`'s doc comment). Left at
      // their old scaled values, they can permanently floor how far Zoom
      // Extents can dolly back in, compounding across repeated rescales.
      // Assigning fresh limits here — proportional to the SAME fit distance
      // the re-pose below uses — makes Zoom Extents the universal recovery
      // action at any model scale, and must happen BEFORE `controls.update()`
      // clamps the eye→target distance, exactly like `applyRescaleToView`.
      //
      // Routed through the shared `syncWorldLengthViewState` (delta-review
      // Finding 1) rather than assigning `limits` directly: the fresh
      // `far` this resync computes must carry the grid footprint and axes
      // half-length along with it in the same lockstep, or a big enough
      // fit distance pushes `far` past the fixed axes/grid extent and their
      // ends become visible mid-scene. The ratio is `far`'s own before/after
      // — `scaleViewLimits` applied to the CURRENT (possibly already
      // rescaled) limits at that ratio reproduces the exact same absolute
      // `limits` `zoomExtentsViewLimits` derives from ground truth, because
      // every path that has touched these limits already scaled all four
      // fields by one consistent factor from `MOUNT_LIMITS` — so recovering
      // via a ratio is exactly as self-healing here as the absolute
      // recompute it replaces, while also being the form the grid/axes need.
      const limits = zoomExtentsViewLimits(distance)
      const ratio = limits.far / worldLimits.far
      syncWorldLengthViewState(ratio)

      // Keep the current view direction; re-target at box center.
      const dir = new THREE.Vector3()
      dir.subVectors(camera.position, controls.target).normalize()
      controls.target.copy(center)
      camera.position.copy(center).addScaledVector(dir, distance)
      if (rig.projection === 'parallel') {
        rig.frameOrthoToRadius(halfDiag, 1.2, el.clientWidth / el.clientHeight)
      }
      camera.updateProjectionMatrix()
      settleCameraInput()
      controls.update()
      scheduleRender()
    }

    /** See `ViewportApi.zoomToWorldBounds`'s doc comment — the same framing
     * steps `zoomExtents` runs (fit distance, view-limit resync, re-target),
     * against an explicit box instead of one measured from the rendered
     * scene groups. */
    function zoomToWorldBounds(
      min: [number, number, number],
      max: [number, number, number],
      inset: { left: number; right: number } = framingInset,
    ): void {
      const box = new THREE.Box3(
        new THREE.Vector3(min[0], min[1], min[2]),
        new THREE.Vector3(max[0], max[1], max[2]),
      )
      const center = new THREE.Vector3()
      box.getCenter(center)
      const halfDiag = Math.max(box.getBoundingSphere(new THREE.Sphere()).radius, 1e-6)
      // Windows over either side leave `w - left - right` pixels: fit the
      // sphere across that width too (the framing distance alone fits the
      // height). Together they never take more than 80% of the width.
      const w = Math.max(el.clientWidth, 1)
      const h = Math.max(el.clientHeight, 1)
      let left = Math.max(inset.left, 0)
      let right = Math.max(inset.right, 0)
      const covered = left + right
      if (covered > w * 0.8) {
        left *= (w * 0.8) / covered
        right *= (w * 0.8) / covered
      }
      const widthFit = left + right > 0 ? Math.max(1, h / (w - left - right)) : 1
      const distance = rig.perspectiveFramingDistance(halfDiag, 1.2) * widthFit

      const limits = zoomExtentsViewLimits(distance)
      const ratio = limits.far / worldLimits.far
      syncWorldLengthViewState(ratio)

      const dir = new THREE.Vector3()
      dir.subVectors(camera.position, controls.target).normalize()
      // Center the set in the uncovered part: move the target by half the
      // difference between the covered widths (world units at the set's
      // depth), so the set shows that far off the canvas center.
      const shift = (right - left) / 2
      const halfH =
        rig.projection === 'parallel'
          ? halfDiag * 1.2 * widthFit
          : distance * Math.tan(THREE.MathUtils.degToRad(rig.perspective.fov) / 2)
      const target = insetFramingTarget(center, dir, camera, shift * ((2 * halfH) / h))
      controls.target.copy(target)
      camera.position.copy(target).addScaledVector(dir, distance)
      if (rig.projection === 'parallel') {
        rig.frameOrthoToRadius(halfDiag * widthFit, 1.2, el.clientWidth / el.clientHeight)
      }
      camera.updateProjectionMatrix()
      settleCameraInput()
      controls.update()
      scheduleRender()
    }

    /**
     * The visible model's bounds (like zoomExtents, same group set —
     * sketches count as model geometry, guides stay excluded, hidden
     * geometry is skipped), with the world-length view limits resynced from
     * its fit distance exactly like `zoomExtents`, so a rescale+undo does
     * not leave stale clamps. Null for an empty scene (no fit distance to
     * resync against, like `zoomExtents`' own early return).
     */
    function resyncViewLimitsToVisibleModel(): { box: THREE.Box3; radius: number; fitDistance: number } | null {
      const box = visibleModelBox()
      if (box.isEmpty()) return null
      const radius = box.getBoundingSphere(new THREE.Sphere()).radius
      const fitDistance = rig.perspectiveFramingDistance(radius, 1.2)
      const limits = zoomExtentsViewLimits(fitDistance)
      syncWorldLengthViewState(limits.far / worldLimits.far)
      return { box, radius, fitDistance }
    }

    function setStandardView(view: StandardView): void {
      // Eye direction (target → camera) in the Z-up world. Up is always world-up
      // +Z so orbit keeps pivoting around Z (Top/Bottom dodge the gimbal via a
      // tiny tilt baked into their eye direction — see POLE_TILT).
      const spec = STANDARD_VIEWS[view]

      // A Scene transition's tween would keep re-posing the rig every frame
      // and land on the scene's pose, silently losing this click.
      cancelCameraTween()

      // The visible bounds serve two purposes. Every view uses them to
      // resync the world-length view limits (delta-review Finding 2). Only
      // Iso also re-frames from them; the six axis views just turn the
      // camera about the current orbit target and keep the distance and the
      // orthographic zoom, so the on-screen scale never changes (#52). An
      // empty scene keeps the current target and distance.
      const fit = resyncViewLimitsToVisibleModel()
      const reframe = view === 'iso' && fit !== null

      const center = new THREE.Vector3()
      let distance: number
      let radius = 0
      if (fit !== null && reframe) {
        radius = fit.radius
        fit.box.getCenter(center)
        distance = fit.fitDistance
      } else {
        center.copy(controls.target)
        distance = controls.getDistance()
        // The resync sized the limits to the model; the kept distance may
        // be well beyond it.
        admitPoseDistance(distance)
      }

      const eye = new THREE.Vector3(spec.eye[0], spec.eye[1], spec.eye[2]).normalize()
      camera.up.set(0, 0, 1)
      controls.target.copy(center)
      camera.position.copy(turnedEyePosition(center, eye, distance))
      // Parallel: only Iso sizes the frustum from the box radius (design §1);
      // the axis views and the empty scene keep the current frustum and zoom.
      if (rig.projection === 'parallel' && reframe) {
        rig.frameOrthoToRadius(radius, 1.2, el.clientWidth / el.clientHeight)
      }
      camera.updateProjectionMatrix()
      settleCameraInput()
      controls.update()
      scheduleRender()
    }

    // ---- View die (docs/design/view-die.md §2.3) ----
    // The orbit target and distance of the in-flight die turn. A die turn
    // orbits that fixed target at that fixed distance (`tweenViewTurn`), so
    // a second click during a turn starts from the same sphere, and other
    // camera commands (Zoom Extents, a projection toggle, fly) cancel it
    // first. Cleared when the tween ends, is superseded, or is cancelled.
    let viewTurn: { target: THREE.Vector3; distance: number } | null = null
    function setViewDirection(eyeDir: [number, number, number], opts: { tween?: boolean } = {}): void {
      const dir = new THREE.Vector3(eyeDir[0], eyeDir[1], eyeDir[2])
      if (dir.lengthSq() < 1e-12) return
      dir.normalize()
      // Looking along ±Z with world-up +Z is degenerate; use the shared tilt.
      if (Math.hypot(dir.x, dir.y) < POLE_TILT) dir.set(0, -POLE_TILT, dir.z >= 0 ? 1 : -1).normalize()
      const live = getCameraState()
      const pending = viewTurn
      const target = pending !== null ? pending.target.clone() : new THREE.Vector3(live.target[0], live.target[1], live.target[2])
      const distance = pending !== null
        ? pending.distance
        : new THREE.Vector3(live.eye[0], live.eye[1], live.eye[2]).distanceTo(target)
      const eye = target.clone().addScaledVector(dir, distance)
      // Resync the world-length view limits as a standard view does.
      resyncViewLimitsToVisibleModel()
      admitPoseDistance(distance)
      const mine = { target, distance }
      viewTurn = mine
      tweenViewTurn(
        target,
        distance,
        dir,
        {
          projection: live.projection,
          fovDeg: live.fovDeg,
          parallelHeight: live.parallelHeight,
          eye: [eye.x, eye.y, eye.z],
          target: [target.x, target.y, target.z],
          up: [0, 0, 1],
        },
        opts.tween === false ? 0 : 200,
        () => { if (viewTurn === mine) viewTurn = null },
      )
    }

    /**
     * A die turn's tween (view-die design §2.3): the eye orbits the FIXED
     * `target` at the FIXED `distance`, its direction rotating from where it
     * is to `dir` (`viewTurn.ts`: no straight-line eye lerp, so a flip never
     * passes through the target and the pivot never drifts), up easing from
     * the screen's present up to world +Z, fov and parallel height held, then lands exactly on `final`. Shares
     * the camera tween slot, so any camera input that cancels a tween
     * cancels this one with `controls.target` already the true target.
     */
    function tweenViewTurn(
      target: THREE.Vector3,
      distance: number,
      dir: THREE.Vector3,
      final: Parameters<typeof applyCameraState>[0],
      durationMs: number,
      onDone?: (completed: boolean) => void,
    ): void {
      supersedeCameraTween()
      const live = getCameraState()
      const start = new THREE.Vector3(live.eye[0], live.eye[1], live.eye[2]).sub(target)
      if (!shouldAnimateCamera(durationMs, prefersReducedMotion(), getAnimateViewChanges()) || start.lengthSq() < 1e-18) {
        applyCameraState(final)
        noteCameraMoved()
        onDone?.(true)
        return
      }
      start.normalize()
      const from: V3 = [start.x, start.y, start.z]
      const rotation = viewTurnRotation(from, [dir.x, dir.y, dir.z])
      const center: V3 = [target.x, target.y, target.z]
      const screenUp = new THREE.Vector3(0, 1, 0).applyQuaternion(camera.quaternion)
      const upAt = viewTurnUp(from, [screenUp.x, screenUp.y, screenUp.z], rotation, [dir.x, dir.y, dir.z])
      const height = live.parallelHeight
      const t0 = performance.now()
      const eye = new THREE.Vector3()
      const up = new THREE.Vector3()
      const step = (): void => {
        const raw = Math.min(1, (performance.now() - t0) / durationMs)
        const t = easeCameraTween(raw)
        const at = viewTurnEye(center, distance, from, rotation, t)
        eye.set(at[0], at[1], at[2])
        up.set(...upAt(t))
        rig.applyPose(eye, target, up, live.fovDeg)
        if (rig.projection === 'parallel' && height !== undefined) rig.setParallelHeight(height)
        controls.target.copy(target)
        stopInertia(controls)
        controls.update()
        scheduleRender()
        if (raw < 1) {
          cameraTween = { raf: requestAnimationFrame(step), onDone }
          return
        }
        cameraTween = null
        applyCameraState(final)
        noteCameraMoved()
        onDone?.(true)
      }
      cameraTween = { raf: requestAnimationFrame(step), onDone }
    }

    // A die drag orbits through OrbitControls' own rotate (`rotateLeft`/
    // `rotateUp`, the same `_rotateLeft`/`_rotateUp` its pointer path calls),
    // so damping, the polar clamp and the change events behave exactly like
    // the Orbit tool. The die keeps its own pointer capture, so no
    // OrbitControls pointer state exists to get stuck; 'start'/'end' are
    // dispatched by hand so the tween cancels and the dock fades like any drag.
    let dieOrbiting = false
    function beginOrbitDrag(): void {
      if (dieOrbiting) return
      dieOrbiting = true
      controls.dispatchEvent({ type: 'start' })
    }
    /** Turn the view as a pointer drag of this many CSS pixels would. */
    function rotateByDrag(dxPx: number, dyPx: number): void {
      const h = el.clientHeight > 0 ? el.clientHeight : 1
      controls.rotateLeft((2 * Math.PI * dxPx) / h)
      controls.rotateUp((2 * Math.PI * dyPx) / h)
      scheduleRender()
    }
    function orbitDrag(dxPx: number, dyPx: number): void {
      if (!controls.enabled) return
      beginOrbitDrag()
      rotateByDrag(dxPx, dyPx)
    }
    function endOrbitDrag(): void {
      if (!dieOrbiting) return
      dieOrbiting = false
      controls.dispatchEvent({ type: 'end' })
    }
    function notifyCameraOrientation(): void {
      const listeners = cameraOrientationListenersRef.current
      if (listeners.size === 0) return
      const q = camera.quaternion
      const last = cameraOrientationRef.current
      if (q.x === last[0] && q.y === last[1] && q.z === last[2] && q.w === last[3]) return
      const next: [number, number, number, number] = [q.x, q.y, q.z, q.w]
      cameraOrientationRef.current = next
      for (const cb of listeners) cb(next)
    }
    function subscribeCameraOrientation(cb: (q: [number, number, number, number]) => void): () => void {
      cameraOrientationListenersRef.current.add(cb)
      const q = camera.quaternion
      cameraOrientationRef.current = [q.x, q.y, q.z, q.w]
      cb(cameraOrientationRef.current)
      return () => { cameraOrientationListenersRef.current.delete(cb) }
    }

    /** A view change has put the camera at a new pose: drop the inertia left
     *  over, and end a scroll still running so that its next event starts as a
     *  new one, leveled and aimed from that pose. An animated change calls this
     *  when it lands, not when it starts: a scroll's momentum would otherwise
     *  begin anew at once and cancel the move the person asked for. */
    function settleCameraInput(): void {
      scrollGesture.finish()
      stopInertia(controls)
    }

    function setCamera(
      position: [number, number, number],
      target: [number, number, number],
      up: [number, number, number],
      fovDeg: number,
      projection: Projection = 'perspective',
    ): void {
      // Test-pinning helper (__hew_test.setCamera) and hew.view.camera's
      // live bridge share this. Always poses the PERSPECTIVE camera first,
      // regardless of the REQUESTED `projection`: `CameraRig.toggleProjection`'s
      // perspective->parallel half (`matchOrthoToPerspective`) derives the
      // ortho frustum from the perspective camera's CURRENT pose/fov, so a
      // 'parallel' request still needs a correctly-posed perspective camera
      // to toggle FROM — hence forcing to perspective up front (whatever
      // the rig's prior projection was) rather than only when the request
      // itself is perspective. Routed through the SAME
      // rebindControlsForProjectionChange helper the interactive Camera ▸
      // Parallel Projection toggle uses (below) instead of reassigning
      // `camera` inline — forcing the rig's projection without also
      // rebuilding OrbitControls left `controls` bound to the now-inactive
      // camera, permanently freezing input (OrbitControls binds to one
      // camera for its whole lifetime; a projection change can't just
      // mutate `.object`).
      admitPoseDistance(Math.hypot(position[0] - target[0], position[1] - target[1], position[2] - target[2]))
      if (rig.projection !== 'perspective') {
        rig.toggleProjection(controls.target)
        rebindControlsForProjectionChange()
      }
      rig.perspective.position.set(position[0], position[1], position[2])
      controls.target.set(target[0], target[1], target[2])
      rig.perspective.up.set(up[0], up[1], up[2])
      rig.setFov(fovDeg)
      if (projection === 'parallel') {
        rig.toggleProjection(controls.target)
        rebindControlsForProjectionChange()
      }
      settleCameraInput()
      controls.update()
      scheduleRender()
    }

    function renderPrintPages(pages: PrintPageRequest[], opts: PrintRenderOptions, onProgress?: (done: number, total: number) => void): Promise<Blob[]> {
      // Handles are gathered at call time: `originAxes` is rebuilt on a theme
      // change, so a captured reference would go stale.
      return runPrintPass(
        {
          renderer,
          scene: threeScene,
          rig,
          sceneRenderer,
          ambient,
          dirLight,
          lightRig: MODEL_LIGHT_RIG.light,
          // Read when the pass ends: the theme may change while it runs.
          get reflectionStrength() { return REFLECTION_STRENGTH[currentTheme] },
          gridAxes: [infiniteGrid.mesh, originAxes],
          hideAlways: [partAxesRoot, cueLayer.group, drawPlaneCueLayer.group, faceCueLayer.group, previewGroup, siblingPreviewGroup, sceneRenderer.sectionGroup, ...(navigationMarksGroup === null ? [] : [navigationMarksGroup])],
          viewportCssSize: () => ({ width: el.clientWidth, height: el.clientHeight }),
          liveTheme: () => readAppliedTheme(),
          liveSection: () => getSectionState(),
        },
        pages,
        opts,
        onProgress,
      )
    }

    function getPrintView(): ReturnType<ViewportApi['getPrintView']> {
      const cam = rig.active
      const dir = controls.target.clone().sub(cam.position)
      if (dir.lengthSq() < 1e-18) cam.getWorldDirection(dir)
      dir.normalize()
      const o = rig.orthographic
      // The inactive ortho camera tracks the perspective one's framing only
      // through toggles/tweens; under perspective, size it from the live
      // distance/fov the same way `toggleProjection` would.
      let w: number
      let h: number
      if (rig.projection === 'parallel') {
        w = (o.right - o.left) / o.zoom
        h = (o.top - o.bottom) / o.zoom
      } else {
        const dist = Math.max(cam.position.distanceTo(controls.target), 1e-6)
        h = 2 * dist * Math.tan((rig.perspective.fov * Math.PI) / 360)
        w = h * rig.perspective.aspect
      }
      return {
        dir: [dir.x, dir.y, dir.z],
        up: [cam.up.x, cam.up.y, cam.up.z],
        target: [controls.target.x, controls.target.y, controls.target.z],
        projection: rig.projection,
        orthoSize: { w, h },
        aspect: el.clientWidth / Math.max(1, el.clientHeight),
      }
    }

    function computePrintExtent(
      dir: [number, number, number],
      up: [number, number, number],
      opts: {
        includeSketches: boolean
        includeAnnotations: boolean
        restrictTo: { objects: Set<bigint>; instances: Set<bigint> } | null
        hiddenOverride?: { objects: bigint[]; instances: bigint[] } | null
      },
    ): ViewPlaneExtent {
      const override = opts.hiddenOverride ?? null
      // Isolation and Hide Rest never reach a print: measure the document as
      // the person hid it, which `beginPrintPass` restores for the walk.
      if (opts.restrictTo === null && override === null && isolationCtl.state() === null && isEmptyRest(hiddenRest)) return computeViewPlaneExtent(sceneRenderer, dir, up, opts)
      // Selection extent / a Scene's hidden set: measure with the pass's
      // visibility applied (begun and ended around the walk — no render).
      sceneRenderer.beginPrintPass({ style: 'shaded', restrictTo: opts.restrictTo, includeGuides: true, hiddenOverride: override })
      try {
        return computeViewPlaneExtent(sceneRenderer, dir, up, { includeSketches: opts.restrictTo === null && opts.includeSketches, includeAnnotations: opts.includeAnnotations })
      } finally {
        sceneRenderer.endPrintPass()
      }
    }

    /** Per-frame guide upkeep, shared by the animation loop and `captureFrame`
     *  (which renders out-of-band): screen-constant dashes, and each line
     *  guide's drawn stretch sized to the view — a fixed long segment loses the
     *  depth test to the face it lies on (guideWindow.ts). */
    function syncGuides(effDist: number): void {
      const wpp = rig.worldPerPixel(effDist, el.clientHeight)
      sceneRenderer.updateGuideDashScale(wpp)
      const dir = camera.getWorldDirection(new THREE.Vector3())
      sceneRenderer.updateGuideExtents({
        focus: [controls.target.x, controls.target.y, controls.target.z],
        eye: [camera.position.x, camera.position.y, camera.position.z],
        dir: [dir.x, dir.y, dir.z],
        spanAtFocus: wpp * Math.max(el.clientWidth, el.clientHeight),
        perspective: rig.projection === 'perspective',
      })
    }

    function captureFrame(): { width: number; height: number; cssWidth: number; cssHeight: number; pixels: Uint8Array } {
      // Mirror the per-frame camera-dependent updates of the animation loop
      // (this renders out-of-band, without going through it) so a captured
      // frame is exactly what the loop would put on screen for this pose.
      const effDist = rig.projection === 'parallel' ? rig.effectiveDistance(controls.getDistance()) : null
      infiniteGrid.update(camera.position, effDist)
      updatePartAxesFrame()
      updateOriginAxesFrame(originAxes, wasmScene)
      clampOriginAxes(originAxes, rig, el.clientHeight)
      syncGuides(rig.effectiveDistance(controls.getDistance()))
      // The sibling mirrors too: a capture between a tool's `clearPreview`
      // and the next loop frame must not draw clones of disposed geometry.
      siblingPreview.sync()
      // The transform tools' hover highlight is pre-click feedback, not the
      // model: a Scene thumbnail or an API capture leaves it out.
      // The face cue (OW-14) and a navigation device's pivot are the same
      // kind of feedback.
      const hoverWasVisible = sceneRenderer.hoverGroup.visible
      const faceCueWasVisible = faceCueLayer.group.visible
      const marksWereVisible = navigationMarksGroup?.visible ?? false
      sceneRenderer.hoverGroup.visible = false
      faceCueLayer.group.visible = false
      if (navigationMarksGroup !== null) navigationMarksGroup.visible = false
      try {
        renderer.render(threeScene, camera)
      } finally {
        sceneRenderer.hoverGroup.visible = hoverWasVisible
        faceCueLayer.group.visible = faceCueWasVisible
        if (navigationMarksGroup !== null) navigationMarksGroup.visible = marksWereVisible
      }
      const gl = renderer.getContext()
      const width = gl.drawingBufferWidth
      const height = gl.drawingBufferHeight
      const pixels = new Uint8Array(width * height * 4)
      gl.readPixels(0, 0, width, height, gl.RGBA, gl.UNSIGNED_BYTE, pixels)
      return { width, height, cssWidth: renderer.domElement.clientWidth, cssHeight: renderer.domElement.clientHeight, pixels }
    }

    /**
     * Tape Measure's "resize the model?" (design tool-parity §3): after
     * `rescale_document(factor)` commits, the kernel has scaled every
     * object/sketch/guide about the WORLD ORIGIN, but every view-side
     * world-length quantity stayed at its OLD (pre-rescale) value — left
     * staring at the OLD framing, with view limits sized for the OLD model.
     * Scaling the eye/target about that SAME origin by the SAME factor
     * (`scaleCameraAboutOrigin`) keeps the apparent view IDENTICAL: the
     * model just "is" the new size, at the same apparent angular size,
     * because camera-to-target distance grows/shrinks with it. But that
     * alone isn't sufficient — every OTHER world-length view quantity must
     * move in the same lockstep, or the rescale re-introduces exactly the
     * kind of "old framing" mismatch this function exists to prevent, just
     * one level down:
     *
     *  - `controls.minDistance`/`maxDistance` (`scaleViewLimits`) — left
     *    fixed, a big enough factor pins the eye→target distance at the old
     *    `maxDistance` instead of the intended (scaled) distance, and Zoom
     *    Extents can't recover either (same clamp).
     *  - `camera.near`/`far` (`scaleViewLimits`, then
     *    `updateProjectionMatrix()`) — left fixed, `far` far-clips most of
     *    the now-much-bigger model; on a SHRINK factor, `near` must shrink
     *    too or it near-clips a model that now sits entirely closer than
     *    the old fixed `near`. This also protects an UNDO of the rescale:
     *    camera moves are outside undo by design (see below), so undoing
     *    restores the pre-rescale model but leaves the camera limits at
     *    their scaled values — which is exactly what keeps the restored
     *    model inside the frustum instead of the old (comparatively tiny)
     *    `far` far-clipping it into a blank viewport.
     *  - the ground grid's plane footprint (`InfiniteGrid.scaleAboutOrigin`)
     *    and the origin axes' half-length (`axesHalfLength` +
     *    `rebuildOriginAxes`) — both fixed world lengths sized to stay
     *    comfortably beyond the camera's far-clip at construction; left
     *    unscaled, a big enough factor leaves the grid's edge or the axes'
     *    endpoints visible inside the frustum instead of running off it.
     *    (Shared with `zoomExtents`/`setStandardView` via
     *    `syncWorldLengthViewState` — see its doc comment.)
     *  - the section plane — the kernel scaled the document's own, and the
     *    viewport's copy is read back from it (`readSectionPlaneFromKernel`),
     *    never scaled a second time here; left stale, an active cut lands at
     *    the wrong position in the now-rescaled model. This is deliberately
     *    handled HERE ONLY, not inside
     *    `syncWorldLengthViewState`: the plane is anchored to the MODEL, and
     *    this is the one caller where the model itself actually changed
     *    size. `zoomExtents`/`setStandardView` call the same shared helper
     *    to recover from stale grid/axes/limits on a mere REFRAME — the
     *    model never moved in either, so scaling the plane there would slide
     *    an active cut away from the (unchanged) geometry it's slicing,
     *    corrupting it for a reason that has nothing to do with a reframe.
     *
     * The camera, its limits, the grid and the axes are a view-side
     * adjustment only — none of it has an undo of its own (all outside undo
     * by design in this app), so it is applied on the forward commit only;
     * undoing the rescale does not restore any of these to their pre-rescale
     * values. (The section plane is the kernel's: `runUndo`/`runRedo` read
     * it back when the step changed it.) There is no generic hook to do so:
     * `runUndo`/`runRedo` resolve through the kernel's `DocChange`, which
     * carries no op-kind signal that would let them recognize "this undo
     * was specifically a rescale" without new kernel plumbing this fix
     * doesn't add.
     */
    function applyRescaleToView(factor: number): void {
      const { eye, target } = scaleCameraAboutOrigin(
        [camera.position.x, camera.position.y, camera.position.z],
        [controls.target.x, controls.target.y, controls.target.z],
        factor,
      )
      // Limits/grid/axes BEFORE the pose: `controls.update()` below clamps
      // the eye→target distance to [minDistance, maxDistance] — scale those
      // first via the shared sync helper, or the very re-pose this function
      // exists to do gets clamped right back to the old (unscaled) bound.
      // A document rescale's own factor already IS the far ratio this
      // helper wants (unlike `zoomExtents`/`setStandardView`, which derive
      // theirs from a freshly-measured fit distance).
      syncWorldLengthViewState(factor)
      camera.position.set(eye[0], eye[1], eye[2])
      controls.target.set(target[0], target[1], target[2])
      settleCameraInput()
      controls.update()

      // The section plane is model-anchored: the kernel moved it with the
      // model (see this function's doc comment for the asymmetry vs
      // `zoomExtents`/`setStandardView`, which never touch it).
      readSectionPlaneFromKernel()
    }

    /** Take the section plane the kernel holds after a step that moved it
     *  (a resize of the model, or that step's undo or redo). */
    function readSectionPlaneFromKernel(): void {
      const json = wasmSceneRef.current.section_plane_json()
      const plane = json === undefined ? null : parseSectionJson(JSON.parse(json))
      if (plane !== undefined) setSectionPlane(plane)
    }

    /** Runs a history step, and takes the section plane from the kernel when
     *  the step changed it (undo and redo of a resize do). */
    function stepHistory(step: () => DocChangeJs): void {
      const before = wasmSceneRef.current.section_plane_json()
      applyHistoryChange(step())
      if (wasmSceneRef.current.section_plane_json() !== before) readSectionPlaneFromKernel()
    }

    function getCamera(): {
      position: [number, number, number]
      target: [number, number, number]
      fovDeg: number
    } {
      return {
        position: [camera.position.x, camera.position.y, camera.position.z],
        target: [controls.target.x, controls.target.y, controls.target.z],
        fovDeg: rig.fovDeg,
      }
    }

    // The pose a scene camera was last applied at, with the `up` it stored.
    // The live camera keeps a level up (`levelledUp`), but a stored
    // pitched `up` is what the scene holds: while the camera is still at
    // that pose it reads back as stored, so activating a scene does not
    // look like a change to it. Moving the camera by any means drops it.
    let appliedPose: {
      eye: [number, number, number]
      target: [number, number, number]
      up: [number, number, number]
    } | null = null

    /**
     * The camera's full working view, for document-save persistence
     * (docs/design/camera.md §5) — unlike the test-only `getCamera`
     * (always perspective-shaped, reads `controls.target` directly), this
     * covers BOTH projections and derives `target` fresh from the live
     * camera pose rather than trusting `controls.target`, which goes stale
     * while a walkthrough tool (Position Camera/Look Around/Walk, design
     * §4) has OrbitControls disabled and never touches it mid-gesture.
     *
     * The target sits at the plain orbit distance under either
     * projection; the parallel frame's height travels separately as
     * `parallelHeight` (kernel `CameraState.parallel_height`), which
     * `applyCameraState` sets on the orthographic frustum directly after
     * its toggle. (Before the field existed the parallel target encoded
     * the frustum height as a distance, which made an imported SketchUp
     * parallel view, whose eye sits far from its target, read as drifted
     * from the Scene it came from.)
     */
    function liveCameraState(): {
      projection: Projection
      fovDeg: number
      parallelHeight: number
      eye: [number, number, number]
      target: [number, number, number]
      up: [number, number, number]
    } {
      const forward = currentForward()
      const eye = currentEye()
      // The orbit distance under either projection: the parallel frame's
      // height travels as `parallelHeight`, so the target no longer has
      // to encode it (a saved parallel view keeps its real target, and a
      // Scene captured from one compares equal to itself).
      const dist = controls.getDistance()
      const target: [number, number, number] = [
        eye[0] + forward[0] * dist,
        eye[1] + forward[1] * dist,
        eye[2] + forward[2] * dist,
      ]
      const tol = 1e-5 * Math.max(1, dist)
      let atApplied =
        appliedPose !== null &&
        appliedPose.eye.every((v, i) => Math.abs(v - eye[i]) <= tol) &&
        appliedPose.target.every((v, i) => Math.abs(v - target[i]) <= tol)
      if (atApplied && appliedPose !== null) {
        // The same eye and target can carry another `up` (a view turned over
        // in place), which is not the pose that was applied.
        const level = levelledUp(appliedPose.eye, appliedPose.target, appliedPose.up)
        atApplied = Math.abs(level[0] - camera.up.x) + Math.abs(level[1] - camera.up.y) + Math.abs(level[2] - camera.up.z) <= 1e-4
      }
      return {
        projection: rig.projection,
        fovDeg: rig.fovDeg,
        parallelHeight: rig.heightAtTarget(dist),
        eye,
        target,
        up: atApplied && appliedPose !== null ? appliedPose.up : [camera.up.x, camera.up.y, camera.up.z],
      }
    }

    /**
     * `liveCameraState` as the document, a Scene and the API take it: level.
     * Only a 3D mouse with the horizon unlocked rolls the camera, and a
     * stored camera has no roll. The view on screen keeps its own.
     */
    function getCameraState(): ReturnType<typeof liveCameraState> {
      const state = liveCameraState()
      const atApplied = appliedPose !== null && state.up === appliedPose.up
      return atApplied ? state : { ...state, up: levelledUp(state.eye, state.target, state.up) }
    }

    /**
     * Restores a full camera view (docs/design/camera.md §5) — the load
     * complement of `getCameraState`. Normalizes to perspective FIRST
     * regardless of the target projection: `CameraRig.toggleProjection`'s
     * math always derives from the perspective camera's CURRENT pose (its
     * own doc comment), so that pose has to be the freshly-restored one
     * before any toggle runs, in EITHER direction.
     *
     * `controls.target` is set to the RESTORED target FIRST, before either
     * toggle: `rebindControlsForProjectionChange` rebuilds `controls` and
     * calls `controls.update()` on it, which — like the walkthrough-exit
     * reseed above — unconditionally re-aims the camera at WHATEVER
     * `controls.target` currently is. Toggling with the OLD (pre-restore)
     * target still in place would silently re-aim the freshly-restored
     * camera at the wrong point the instant the ortho rebind runs.
     */
    function applyCameraState(state: {
      projection: Projection
      fovDeg: number
      parallelHeight?: number
      aspectRatio?: number
      eye: [number, number, number]
      target: [number, number, number]
      up: [number, number, number]
    }, moveFollows = false): void {
      admitCameraState(state)
      const targetVec = new THREE.Vector3(state.target[0], state.target[1], state.target[2])
      controls.target.copy(targetVec)
      if (rig.projection === 'parallel') {
        rig.toggleProjection(targetVec)
        rebindControlsForProjectionChange()
      }
      rig.perspective.position.set(state.eye[0], state.eye[1], state.eye[2])
      rig.perspective.up.set(state.up[0], state.up[1], state.up[2])
      rig.perspective.lookAt(targetVec)
      // The orientation is now exact; what stays on `camera.up` is the axis
      // OrbitControls turns about, so a roll-free pose keeps the world's.
      const levelled = levelledUp(state.eye, state.target, state.up)
      rig.perspective.up.set(levelled[0], levelled[1], levelled[2])
      appliedPose = { eye: state.eye, target: state.target, up: state.up }
      rig.setFov(state.fovDeg)
      // A scene camera holding a frame ratio: hold it (set before the
      // parallel toggle so the frustum is sized through the fit).
      rig.setFrameAspect(state.aspectRatio ?? null)
      rig.perspective.updateProjectionMatrix()
      if (state.projection === 'parallel') {
        rig.toggleProjection(targetVec)
        rebindControlsForProjectionChange()
        // The toggle sized the frustum from the eye distance; a saved
        // parallel view spans its own height at the target, whatever that
        // distance (an imported SketchUp plan sits far above its floor).
        if (state.parallelHeight !== undefined && Number.isFinite(state.parallelHeight) && state.parallelHeight > 0) {
          rig.setParallelHeight(state.parallelHeight)
        }
      }
      controls.target.copy(targetVec)
      rig.syncInactiveCamera(targetVec)
      holdFramePose(state)
      if (moveFollows) stopInertia(controls)
      else settleCameraInput()
      controls.update()
      scheduleRender()
    }

    // ---- Scene frame hold (D5 viewport fit) ----
    // A scene camera that stores an aspect ratio is fitted into the window
    // (`CameraRig.setFrameAspect`) only while that camera is what is shown.
    // The fit is released the moment the camera is moved to anything else:
    // `noteCameraMoved` (every OrbitControls change: orbit, pan, dolly) and a
    // user-set fov (`rig.setFov`) compare the live pose with the pose the
    // frame was applied at and drop the fit when they differ. Standard
    // views, Zoom Extents and the walk tools all move the camera, so they
    // release it too. A tween in flight is not a departure.
    let framePose: { eye: [number, number, number]; target: [number, number, number]; up: [number, number, number] } | null = null
    function holdFramePose(state: {
      eye: [number, number, number]
      target: [number, number, number]
      up: [number, number, number]
      aspectRatio?: number
    }): void {
      framePose =
        rig.frameAspect === null
          ? null
          : { eye: state.eye, target: state.target, up: levelledUp(state.eye, state.target, state.up) }
    }
    function releaseFrameIfMoved(): void {
      if (framePose === null || cameraTween !== null) return
      const eye = currentEye()
      const forward = currentForward()
      const dist = controls.getDistance()
      const tol = 1e-5 * Math.max(1, dist)
      const target = [eye[0] + forward[0] * dist, eye[1] + forward[1] * dist, eye[2] + forward[2] * dist]
      const moved =
        framePose.eye.some((v, i) => Math.abs(v - eye[i]) > tol) ||
        framePose.target.some((v, i) => Math.abs(v - target[i]) > tol) ||
        Math.abs(framePose.up[0] - camera.up.x) + Math.abs(framePose.up[1] - camera.up.y) + Math.abs(framePose.up[2] - camera.up.z) > 1e-4
      if (!moved) return
      framePose = null
      rig.setFrameAspect(null)
      scheduleRender()
    }

    // ---- Camera tween (docs/design/scenes.md §5 "Tween mechanics") ----
    // One tween at a time; a new one supersedes (its onDone gets `false`).
    let cameraTween: { raf: number; onDone?: (completed: boolean) => void } | null = null

    /** Stop the tween where it is for the view change that replaces it: the
     *  new one starts from the camera as it stands, roll and all. */
    function supersedeCameraTween(): void {
      if (cameraTween === null) return
      cancelAnimationFrame(cameraTween.raf)
      const done = cameraTween.onDone
      cameraTween = null
      done?.(false)
    }

    function cancelCameraTween(): void {
      if (cameraTween === null) return
      cancelAnimationFrame(cameraTween.raf)
      const done = cameraTween.onDone
      cameraTween = null
      // A tween in flight turns the camera on the slerped pitched `up`; the
      // pose it stopped at keeps the world's, or the next orbit pivots about
      // the pitched axis.
      const stopEye = currentEye()
      const fwd = currentForward()
      const stopDist = controls.getDistance()
      const lvl = levelledUp(
        stopEye,
        [stopEye[0] + fwd[0] * stopDist, stopEye[1] + fwd[1] * stopDist, stopEye[2] + fwd[2] * stopDist],
        [camera.up.x, camera.up.y, camera.up.z],
      )
      camera.up.set(lvl[0], lvl[1], lvl[2])
      done?.(false)
    }

    /** A costly snap was left out while the camera was dragged
     *  (`reresolveToolDuringCameraDrag`); the settled camera makes it good. */
    let snapOwedAtSettle = false
    // Debounced "camera settled" notification for drift detection.
    let cameraSettledTimer: ReturnType<typeof setTimeout> | null = null
    function noteCameraMoved(): void {
      releaseFrameIfMoved()
      // What sits under a parked cursor changed with the view (a wheel
      // zoom, a Scene tween, Fly): the hover highlight follows at once, so
      // it never shows other than what a click would take now.
      // One ray for both: the tool's own hover (Scale's grip) re-aims first,
      // so the highlight below sees whether a grip is hot now. No ray while a
      // button is held or a panel covers the pointer.
      const viewTool = toolControllerRef.current?.activeTool
      // Only a tool that re-aims a hover grip or lights what a click would
      // take has any use for the ray; building it costs a layout pass.
      const wantsRay = viewTool?.onViewChanged !== undefined || (viewTool?.clickAcquire?.() ?? null) !== null
      const viewRay = heldButtons === 0 && wantsRay ? heldPointerRay() : undefined
      // A pose set by `lookAt`/the controls reaches `matrixWorld` only at
      // render, and a click can land before it: refresh it here whether or
      // not a ray was built (building one used to do this as a side effect).
      camera.updateMatrixWorld()
      if (viewTool?.onViewChanged !== undefined) viewTool.onViewChanged(viewRay)
      if (viewTool?.hoverFace !== undefined) updateFaceCue(viewTool)
      refreshAcquireHover(viewRay)
      if (cameraSettledTimer !== null) clearTimeout(cameraSettledTimer)
      cameraSettledTimer = setTimeout(() => {
        cameraSettledTimer = null
        // The view stopped under a still cursor: a draw tool's idle plane
        // follows the camera (view-plane inference), so its hover is
        // replayed at the held pointer for the camera as it now stands.
        const settled = toolController.activeTool
        // A face-lighting tool is replayed only while idle: mid-pull its
        // ghost and typed distance are the gesture's, not a hover's.
        const owed = snapOwedAtSettle
        snapOwedAtSettle = false
        if (owed || followsViewPlane(settled) || (hoversFace(settled) && !toolHasArmedGesture(settled))) reResolveAtHeldPointer()
        onCameraSettledRef.current?.()
      }, 250)
    }

    function tweenCameraState(
      state: {
        projection: Projection
        fovDeg: number
        parallelHeight?: number
        aspectRatio?: number
        eye: [number, number, number]
        target: [number, number, number]
        up: [number, number, number]
      },
      durationMs: number,
      onDone?: (completed: boolean) => void,
    ): void {
      supersedeCameraTween()
      if (!shouldAnimateCamera(durationMs, prefersReducedMotion(), getAnimateViewChanges())) {
        applyCameraState(state)
        noteCameraMoved()
        onDone?.(true)
        return
      }
      // With its roll, if it has one: the move starts from what is shown.
      const start = liveCameraState()
      // A projection change switches instantly at the start; the pose then
      // tweens under the destination projection.
      if (start.projection !== state.projection) {
        applyCameraState({ ...start, projection: state.projection }, true)
      }
      // The frame (if the destination holds one) takes hold at the start of
      // the move, so the whole tween renders through the destination's fit;
      // the pose it is armed against is the destination's.
      rig.setFrameAspect(state.aspectRatio ?? null)
      holdFramePose(state)
      // Before the first step, so the way there is not clamped either.
      admitCameraState(state)
      const eye0 = new THREE.Vector3(...start.eye)
      const eye1 = new THREE.Vector3(...state.eye)
      const tgt0 = new THREE.Vector3(...start.target)
      const tgt1 = new THREE.Vector3(...state.target)
      const dist0 = eye0.distanceTo(tgt0)
      const dist1 = eye1.distanceTo(tgt1)
      // Look rotations, slerped — derived through the same lookAt math the
      // cameras use so start/end quaternions match their poses exactly.
      const probe = new THREE.PerspectiveCamera()
      probe.position.copy(eye0)
      probe.up.set(...start.up)
      probe.lookAt(tgt0)
      const q0 = probe.quaternion.clone()
      probe.position.copy(eye1)
      probe.up.set(...state.up)
      probe.lookAt(tgt1)
      const q1 = probe.quaternion.clone()
      const fov0 = start.fovDeg
      const fov1 = state.fovDeg
      // Under parallel the frame's height tweens on its own (the pose math
      // below would size it from the eye distance instead).
      const h0 = start.parallelHeight
      const h1 = state.parallelHeight ?? 2 * dist1 * tanHalfFovRad(fov1)
      const t0 = performance.now()
      const ease = easeCameraTween
      const q = new THREE.Quaternion()
      const eye = new THREE.Vector3()
      const forward = new THREE.Vector3()
      const up = new THREE.Vector3()
      const target = new THREE.Vector3()

      const step = (): void => {
        const raw = Math.min(1, (performance.now() - t0) / durationMs)
        const t = ease(raw)
        eye.lerpVectors(eye0, eye1, t)
        q.slerpQuaternions(q0, q1, t)
        forward.set(0, 0, -1).applyQuaternion(q)
        up.set(0, 1, 0).applyQuaternion(q)
        const dist = dist0 + (dist1 - dist0) * t
        target.copy(eye).addScaledVector(forward, dist)
        rig.applyPose(eye, target, up, fov0 + (fov1 - fov0) * t)
        if (rig.projection === 'parallel') rig.setParallelHeight(h0 + (h1 - h0) * t)
        controls.target.copy(target)
        stopInertia(controls)
        controls.update()
        scheduleRender()
        if (raw < 1) {
          cameraTween = { raf: requestAnimationFrame(step), onDone }
          return
        }
        // Land exactly on the requested state (kills interpolation residue).
        cameraTween = null
        applyCameraState(state)
        noteCameraMoved()
        onDone?.(true)
      }
      cameraTween = { raf: requestAnimationFrame(step), onDone }
    }

    /**
     * Set or clear the section plane from outside the tool (load / Scene
     * activation) — see the ViewportApi doc.
     */
    function setSectionPlane(
      plane: { origin: [number, number, number]; normal: [number, number, number]; active: boolean } | null,
    ): void {
      if (plane === null) {
        sectionManager.delete()
      } else {
        sectionManager.setPlane({ origin: plane.origin, normal: plane.normal, active: plane.active })
      }
      sceneRenderer.setSectionPlane(sectionManager.current)
      onSectionChangedRef.current?.()
      scheduleRender()
    }

    // Test-only world→screen projection (ViewportApi.worldToScreen). Delegates
    // to the same `worldToPixels` the inference-dot overlay uses (hoisted —
    // declared later in this effect). Canvas-relative CSS pixels, top-left
    // origin.
    function rayAtCanvasPoint(x: number, y: number): { origin: [number, number, number]; direction: [number, number, number] } {
      const ndcX = (x / renderer.domElement.clientWidth) * 2 - 1
      const ndcY = -(y / renderer.domElement.clientHeight) * 2 + 1
      const ray = makeWorldRay(ndcX, ndcY, camera)
      return { origin: [...ray.origin], direction: [...ray.direction] }
    }

    function worldToScreenPx(world: [number, number, number]): {
      x: number
      y: number
      behind: boolean
    } {
      return worldToPixels(new THREE.Vector3(world[0], world[1], world[2]))
    }

    /** See `ViewportApi.setUpright`. */
    function setUpright(): void {
      cancelCameraTween()
      const view = controls.target.clone().sub(camera.position)
      if (isInverted([camera.up.x, camera.up.y, camera.up.z], [view.x, view.y, view.z])) {
        camera.up.set(0, 0, 1)
      }
      camera.lookAt(controls.target)
      settleCameraInput()
      controls.update()
      rig.syncInactiveCamera(controls.target)
      scheduleRender()
    }

    function setHomeFraming(scale: number): void {
      // Re-pose the camera at the default 3/4 home view, `scale`× the
      // meter-scale distance (welcome-screen unit choice on a blank
      // document). Same direction and target as the mount-time default —
      // `HOME_EYE_OFFSET` (math.ts), the same constant used there.
      camera.position.set(...homeEye(scale))
      camera.up.set(0, 0, 1)
      controls.target.set(0, 0, 0)
      admitPoseDistance(camera.position.length())
      camera.updateProjectionMatrix()
      settleCameraInput()
      controls.update()
      // Keep the INACTIVE rig camera in sync too — not just whichever is
      // active — so a projection toggle right afterward (a freshly-opened
      // blank document is still perspective by default, and toggling
      // straight to parallel is a real path) lands framed from THIS pose
      // instead of whatever stale placeholder/leftover-zoom pose the
      // long-inactive camera was last left at.
      rig.syncInactiveCamera(controls.target)
      scheduleRender()
    }

    /**
     * The Home view ("reset camera"): tween to the default 3/4 direction
     * (`HOME_EYE_OFFSET`, up +Z) with the whole visible model framed, in
     * perspective at the default field of view. An empty scene falls back to
     * the literal home pose at the unit-aware distance, target at the origin.
     */
    function goHomeView(): void {
      const fit = resyncViewLimitsToVisibleModel()
      const dir = new THREE.Vector3(HOME_EYE_OFFSET[0], HOME_EYE_OFFSET[1], HOME_EYE_OFFSET[2]).normalize()
      let target: [number, number, number] = [0, 0, 0]
      let eye: [number, number, number] = homeEye(homeFramingScale(getLengthUnit()))
      if (fit !== null) {
        // Same framing as Iso: the box centre, at the distance that fits its
        // sphere at the default field of view (the fov the tween lands on).
        const center = fit.box.getCenter(new THREE.Vector3())
        const distance = (fit.radius * 1.2) / tanHalfFovRad(DEFAULT_FOV_DEG)
        target = [center.x, center.y, center.z]
        const e = center.clone().addScaledVector(dir, distance)
        eye = [e.x, e.y, e.z]
      }
      tweenCameraState(
        { projection: 'perspective', fovDeg: DEFAULT_FOV_DEG, eye, target, up: [0, 0, 1] },
        200,
      )
    }

    // The user's own hidden leaves (eye ∪ tag), as the app pushed them, and
    // the live view-only isolation on top. The renderer, the pick filters and
    // (through `getEffectiveHiddenIds`) the kernel all see the merge.
    let baseHidden: { objects: bigint[]; instances: bigint[] } = { objects: [], instances: [] }
    // Every change of the isolation goes through this controller, which
    // reports the targets each time (the app mirrors them into the Scene).
    const isolationCtl = createIsolationController({
      scene: wasmScene,
      baseHidden: () => baseHidden,
      applyHidden: () => applyHidden(),
      frame: (targets) => frameIsolation(targets),
      onCountChange: (shown) => onIsolationChangeRef.current?.(shown),
      onTargetsChange: (targets) => onIsolationTargetsChangeRef.current?.(targets),
    })
    const isolationView = (): IsolationView | null => isolationCtl.state()?.view ?? null

    /** Everything the renderer dims for the open context, when View ▸ Hide
     *  Rest of Model is on; selected nodes and isolation targets stay. */
    function computeHideRest(): HiddenIds {
      if (!hideRestRef.current) return NO_REST
      return resolveHideRest({
        lit: sceneRenderer.getContextLit(),
        objectIds: () => wasmScene.object_ids(),
        instanceIds: () => wasmScene.instance_ids(),
        shown: () => {
          const view = isolationView()
          const objects = new Set<bigint>(view?.explicitObjects)
          const instances = new Set<bigint>(view?.explicitInstances)
          const members = (groupId: bigint): NodeRef[] => wasmScene.group_members(groupId).map(nodeRefFromJs)
          for (const node of selectedIdsRef.current) {
            if (node.kind !== 'object' && node.kind !== 'group' && node.kind !== 'instance') continue
            const leaves = collectLeafIds(node, members)
            for (const id of leaves.objectIds) objects.add(id)
            for (const id of leaves.instanceIds) instances.add(id)
          }
          return { objects, instances }
        },
      })
    }

    /** Re-derive the rest after a change of context, document, selection or
     *  setting; costs the renderer and the kernel nothing when it is the same. */
    function updateHideRest(): void {
      if (sameRest(computeHideRest(), hiddenRest)) return
      applyHidden()
      onHiddenRestChangeRef.current?.()
    }
    updateHideRestRef.current = updateHideRest

    function applyHidden(opts?: { fadeMs?: number }): void {
      const isolation = isolationView()
      hiddenRest = computeHideRest()
      const eff = effectiveHidden(baseHidden, isolation, hiddenRest)
      // A placement hidden, shown, or isolated away mid-gesture gains or
      // loses its mirror on the next sync.
      siblingPreview.invalidate()
      hiddenObjectIdsRef.current = new Set(eff.objects)
      hiddenInstanceIdsRef.current = new Set(eff.instances)
      sceneRenderer.setRestBaseHidden(isEmptyRest(hiddenRest) ? null : baseHidden)
      // Isolation fades within what Hide Rest leaves.
      let fade = isolation === null ? null : isolation.fade
      if (fade !== null && !isEmptyRest(hiddenRest)) {
        const objects = new Set(fade.objects)
        const instances = new Map(fade.instances)
        for (const id of hiddenRest.objects) objects.delete(id)
        for (const id of hiddenRest.instances) instances.delete(id)
        fade = { objects, instances }
      }
      sceneRenderer.setIsolationFade(fade, {
        objects: baseHidden.objects,
        instances: baseHidden.instances,
      })
      const fadeMs = opts?.fadeMs
      if (fadeMs !== undefined && fadeMs > 0 && isolation === null) {
        sceneRenderer.setHiddenFaded(eff.objects, eff.instances, fadeMs)
      } else {
        sceneRenderer.setHidden(eff.objects, eff.instances)
      }
      // A hovered target hidden (or one shown) under a parked cursor: re-pick.
      queueHoverRepick()
      // A face cue resting on what just went away re-resolves at the held pointer.
      queueMutationReplay()
      // A part hidden, shown, or isolated away loses or regains its triad.
      rebuildPartAxes()
      queueAdmitVisibleModel()
      scheduleRender()
    }

    function setHidden(objectIds: bigint[], instanceIds: bigint[], opts?: { fadeMs?: number }): void {
      baseHidden = { objects: [...objectIds], instances: [...instanceIds] }
      // The user's own hidden leaves are never drawn as faded context, so a
      // change to them changes what the isolation fades.
      isolationCtl.rebase()
      applyHidden(opts) // also rebuilds the part axes: a hidden component keeps no triad
    }

    function getEffectiveHiddenIds(): { objects: bigint[]; instances: bigint[] } {
      return effectiveHidden(baseHidden, isolationView(), hiddenRest)
    }

    /** Frame the isolated set (a member target frames its whole instance). */
    /** Pixels windows cover on each side (setFramingInset). */
    let framingInset = { left: 0, right: 0 }

    function frameIsolation(targets: IsolationTarget[]): void {
      // A member frames at its own placement in that instance, never the
      // whole (often much bigger) instance around it.
      const min: [number, number, number] = [Infinity, Infinity, Infinity]
      const max: [number, number, number] = [-Infinity, -Infinity, -Infinity]
      const grow = (lo: ArrayLike<number>, hi: ArrayLike<number>): void => {
        for (let k = 0; k < 3; k++) {
          min[k] = Math.min(min[k], lo[k])
          max[k] = Math.max(max[k], hi[k])
        }
      }
      const others: NodeRef[] = []
      const members = targets.filter((t): t is Extract<IsolationTarget, { kind: 'member' }> => t.kind === 'member')
      // One call for every member: the placements are walked once.
      const b = members.length > 0
        ? wasmScene.objects_world_bounds(
            BigUint64Array.from(members.map((t) => t.object)),
            BigUint64Array.from(members.map((t) => t.instance)),
          )
        : new Float64Array()
      if (b.length === 6) grow([b[0], b[1], b[2]], [b[3], b[4], b[5]])
      else for (const t of members) others.push({ kind: 'instance', id: t.instance })
      for (const t of targets) if (t.kind !== 'member') others.push(t)
      const rest = others.length > 0 ? worldBoundsForSelection(wasmScene, others) : null
      if (rest !== null) grow(rest.min, rest.max)
      if (min[0] <= max[0]) zoomToWorldBounds(min, max)
    }

    function isolate(targets: IsolationTarget[], opts?: { frame?: boolean }): number {
      return isolationCtl.isolate(targets, opts)
    }

    function clearIsolation(): void {
      isolationCtl.clear()
    }

    /** Re-resolve against the live document. True when what draws or hides
     *  changed (the caller then re-pushes the kernel's hidden set); an edit
     *  that leaves the resolved view alone costs no renderer or kernel work. */
    function refreshIsolation(): boolean {
      return isolationCtl.refresh()
    }

    function rebuildPartAxes(): void {
      if (partAxesGroup !== null) {
        partAxesRoot.remove(partAxesGroup)
        disposePartAxes(partAxesGroup)
        partAxesGroup = null
      }
      // Nothing is read or built while the overlay is off.
      if (!partAxesRoot.visible) return
      const ctx = activeContextRef.current
      const editing = editedInstance(ctx, explodeSessionInstanceRef.current)
      // What the renderer leaves undrawn: the user's hidden leaves and the
      // ones an isolation hides (`applyHidden` keeps these two sets).
      const frames = framesForSelection(wasmScene, selectedIdsRef.current, editing, {
        objects: hiddenObjectIdsRef.current,
        instances: hiddenInstanceIdsRef.current,
      })
      if (frames.length === 0) {
        scheduleRender()
        return
      }
      partAxesGroup = buildPartAxes(frames, getResolvedTheme())
      setPartAxesResolution(partAxesGroup, el.clientWidth, el.clientHeight)
      updatePartAxesFrame()
      partAxesRoot.add(partAxesGroup)
      scheduleRender()
    }

    /** Per-frame screen-constant sizing of the part-axes arms. */
    function updatePartAxesFrame(): void {
      if (partAxesGroup === null || !partAxesRoot.visible) return
      updatePartAxesScale(partAxesGroup, ([ox, oy, oz]) =>
        rig.worldPerPixel(camera.position.distanceTo(_partAxesPoint.set(ox, oy, oz)), el.clientHeight))
    }

    function getPartAxesInfo(): { visible: boolean; origins: [number, number, number][] } {
      const origins: [number, number, number][] = partAxesGroup === null
        ? []
        : partAxesGroup.children.map((c) => [...(c.userData.frame as PartFrame).origin] as [number, number, number])
      return { visible: partAxesRoot.visible, origins }
    }

    function setPartAxesVisible(visible: boolean): void {
      partAxesRoot.visible = visible
      rebuildPartAxes()
    }
    rebuildPartAxesRef.current = rebuildPartAxes

    function setRealisticMaterials(on: boolean): void {
      // A change rebuilds every face, as an edit would, but the document is
      // the same: only what holds the old meshes or materials is redone.
      siblingPreview.invalidate()
      sceneRenderer.setRealisticMaterials(on)
      refreshAcquireHover(undefined, true)
      scheduleRender()
    }

    function setAxesVisible(visible: boolean): void {
      originAxes.visible = visible
      // Hidden axes must not snap or flash a cue — gate inference too.
      wasmScene.set_axes_snappable(visible)
      // Keep the grid's own through-origin lines in sync: shown only when
      // the axes are NOT (InfiniteGrid.ts) — never both stacked.
      infiniteGrid.setAxesVisible(visible)
      scheduleRender()
    }

    function setGridVisible(visible: boolean): void {
      infiniteGrid.mesh.visible = visible
      scheduleRender()
    }

    function setViewStyle(style: ViewStyleColors | null): void {
      // Section cut look follows the file; the backdrop goes through the gate.
      viewStyle = documentBackdropColors(style)
      sceneRenderer.setSectionCutStyle(style?.sectionCutColor ?? null, style?.sectionCutWidth ?? null)
      applyBackdrop()
      applyGridColors()
      scheduleRender()
    }

    function getBackdropInfo(): { clearColor: number; groundColor: number; groundFilled: boolean } {
      const g = infiniteGrid.getGroundInfo()
      return { clearColor: renderer.getClearColor(new THREE.Color()).getHex(), groundColor: g.color, groundFilled: g.filled }
    }

    function setRenderMode(mode: RenderMode): void {
      sceneRenderer.setRenderMode(mode)
      // Picking follows the mode (SketchUp's rule): X-ray sees through faces
      // but still lands on them, Wireframe has no faces to land on. One
      // kernel switch covers every snap and face pick; a snap held from the
      // old mode (a face Wireframe no longer has) is let go.
      wasmScene.set_render_mode(mode)
      setPickRenderMode(mode)
      snapService.clearHold()
      // A pick a tool memoized for the held pointer's ray was made under the
      // old mode: the replay builds a fresh Ray object at the pointer, so no
      // per-event cache keyed by the old one (Push/Pull's region pick, Tape
      // Measure's face pick) can answer, then refreshes the cue there.
      reResolveAtHeldPointer()
      reevaluateHoverNow()
      scheduleRender()
    }

    function setTangentEdgesVisible(visible: boolean): void {
      sceneRenderer.setTangentEdgesVisible(visible)
      scheduleRender()
    }

    function setGuidesVisible(visible: boolean): void {
      sceneRenderer.setGuidesVisible(visible)
      // Hidden guides must not snap or flash a cue — gate inference too.
      wasmScene.set_guides_snappable(visible)
      // A hovered guide hidden under a parked cursor must not stay drawn.
      refreshAcquireHover(undefined, true)
      scheduleRender()
    }

    function deleteAllGuides(): void {
      // Explicit guide deletion is as deliberate as an object/group/instance
      // delete (`runDelete`) — a `_recall` can legitimately be anchored to an
      // on-guide point (`snapOnGeometry` treats it as real geometry), so this
      // must disarm the tool's idle recall/rescale-prompt the same way, or a
      // stale reading/affordance survives referencing a point that no longer
      // exists. See `disarmActivePostCommitWindow`.
      disarmActivePostCommitWindow()
      try {
        wasmScene.delete_all_guides()
      } catch (err) {
        handleToast(friendlyErrorText(err))
        return
      }
      sceneRenderer.refreshGuides()
      onDocumentChangedRef.current?.()
      scheduleRender()
    }

    function runDeleteGuide(id: bigint): void {
      // Same reasoning as `deleteAllGuides` above — a single deleted guide
      // can be the exact point an idle recall is anchored to.
      disarmActivePostCommitWindow()
      try {
        wasmScene.delete_guide(id)
      } catch (err) {
        handleToast(friendlyErrorText(err))
        return
      }
      sceneRenderer.refreshGuides()
      onDocumentChangedRef.current?.()
      scheduleRender()
    }

    /**
     * Reset the movable drawing axes (tool-parity §4) to world identity —
     * same commit path as the Drawing Axes tool's own `set_axes` gesture (one undo
     * step, fully recorded/replayable). The origin-axes gizmo and inference
     * both read the frame fresh every frame/query, so nothing else needs
     * refreshing beyond the usual document-changed bookkeeping + a render.
     */
    function resetAxes(): void {
      try {
        wasmScene.set_axes(0, 0, 0, 1, 0, 0, 0, 1, 0)
      } catch (err) {
        handleToast(friendlyErrorText(err))
        return
      }
      onDocumentChangedRef.current?.()
      scheduleRender()
    }

    function runDeleteAnnotation(id: bigint): void {
      // As `runDeleteGuide`: no armed post-commit window may outlive what
      // it points at.
      disarmActivePostCommitWindow()
      try {
        wasmScene.delete_annotation(id)
      } catch (err) {
        handleToast(friendlyErrorText(err))
        return
      }
      sceneRenderer.refreshAnnotations()
      onDocumentChangedRef.current?.()
      scheduleRender()
    }

    function commitAnnotationEditorText(text: string): void {
      const pending = pendingAnnotationEdit
      pendingAnnotationEdit = null
      if (pending === null) return

      if (pending.kind === 'edit') {
        // Blanking out an existing leader's text is a no-op refusal rather
        // than committing an empty label (there is no "restore computed
        // value" concept for a leader the way there is for a dimension's
        // text_override — an empty leader is just a leader with nothing to
        // say, so leave the prior content alone instead).
        // Read again: an Undo or an edit since the editor opened stands, and
        // only the text is written over it. An annotation that is gone takes
        // nothing.
        const current = readAnnotation(wasmScene, pending.id)
        if (current === null) return
        if (current.kind === 'leader' && text.trim() === '') return
        // Nothing typed: writing the text back would add an undo step and
        // drop Redo.
        const edited = current.kind !== 'leader' && text.trim() === '' ? '' : text
        if (edited === pending.initialText) return
        try {
          commitAnnotationText(wasmScene, pending.id, current, text)
        } catch (err) {
          handleToast(friendlyErrorText(err))
          return
        }
        sceneRenderer.refreshAnnotations()
        onDocumentChangedRef.current?.()
        scheduleRender()
        return
      }

      // 'new-leader': an empty commit creates nothing — the user typed
      // nothing worth annotating, so the placed-but-unworded leader is
      // simply dropped (no partial/blank annotation left behind).
      const trimmed = text.trim()
      if (trimmed === '') return
      const { anchorNode, anchorPoint, offset } = pending.leader
      try {
        wasmScene.add_leader_text(
          anchorNode?.kind ?? -1,
          anchorNode?.id ?? 0n,
          new Float64Array(anchorPoint),
          new Float64Array(offset),
          trimmed,
        )
      } catch (err) {
        handleToast(friendlyErrorText(err))
        return
      }
      sceneRenderer.refreshAnnotations()
      onDocumentChangedRef.current?.()
      scheduleRender()
    }

    function cancelAnnotationEditor(): void {
      pendingAnnotationEdit = null
    }

    function getAnnotationLabel(id: bigint): string | null {
      return sceneRenderer.annotationLabelText(id)
    }

    function getAnnotationTextWorldPosition(id: bigint): [number, number, number] | null {
      return sceneRenderer.annotationTextWorldPosition(id)
    }

    function toggleSectionActive(): void {
      sectionManager.toggleActive()
      sceneRenderer.setSectionPlane(sectionManager.current)
      onSectionChangedRef.current?.()
      scheduleRender()
    }

    function getSectionState(): { origin: [number, number, number]; normal: [number, number, number]; active: boolean } | null {
      const p = sectionManager.current
      return p === null ? null : { origin: [...p.origin], normal: [...p.normal], active: p.active }
    }

    function getSectionRenderInfo(
      kind: 'object' | 'instance',
      id: bigint,
    ): {
      widget: boolean
      widgetClipCount: number
      nodeClipCount: number
      clipPlane: { normal: [number, number, number]; constant: number } | null
    } {
      return {
        widget: sceneRenderer.hasSectionWidget(),
        widgetClipCount: sceneRenderer.debugSectionWidgetClipPlaneCount(),
        nodeClipCount: sceneRenderer.debugNodeClipPlaneCount(kind, id),
        clipPlane: sceneRenderer.debugSectionClipPlane(),
      }
    }

    // All formats now go through the one shared Rust writer
    // (`crates/mesh-export`, exposed as `Scene.export`) rather than the
    // app's own retired TypeScript exporters — the three.js scene is not
    // involved for any of them anymore.
    async function exportGlb(cages?: boolean): Promise<Uint8Array | null> {
      return wasmScene.export('glb', 0, cages) ?? null
    }

    async function exportStl(segmentsPerTurn: number, cages?: boolean): Promise<Uint8Array | null> {
      return wasmScene.export('stl', segmentsPerTurn, cages) ?? null
    }

    async function export3mf(cages?: boolean): Promise<Uint8Array | null> {
      return wasmScene.export('3mf', 0, cages) ?? null
    }

    async function exportUsdz(cages?: boolean): Promise<Uint8Array | null> {
      return wasmScene.export('usdz', 0, cages) ?? null
    }

    if (apiRefRef.current !== undefined) {
      const isCapturingInput = (rawKey?: string, code = '', shiftKey = false): boolean => {
        // Asked about the key the typed entry would be handed, not the raw one.
        const press = rawKey === undefined
          ? undefined
          : { key: rawKey, code, shiftKey, ctrlKey: false, metaKey: false, altKey: false }
        const key = press && translateTypedKey(press, effectiveDecimalMark())
        // Field of View typed entry (design §2) has no Tool instance of its
        // own (see the module doc above `activeCameraTool`) but must still
        // own its keys the same way a tool mid-VCB-entry does — the App-level
        // Delete/Backspace handler must not steal Backspace while a FOV
        // digit buffer is open — nor may the keymap take the digit that
        // opens one.
        if (fovEntryBuffer !== null) return true
        if (key !== undefined && fovEntryCapturesKey(key)) return true
        // While busy a model tool takes no typed entry (D45).
        if (busyDropsToolInput()) return false
        if (hostBuffer !== '' && (key === undefined || hostBufferTakes(key))) return true
        const t = toolController.activeTool
        // With a key, honor a tool's per-key capture (Tool.capturesKey) so
        // App-level shortcut gates (Space→Select, Delete/Backspace) agree
        // with the Viewport's own routing about which keys the tool owns.
        if (press !== undefined && 'capturesKey' in t) {
          // The tool's branch is the one where a Shift lock reads the key.
          const toolKey = translateTypedKey(press, effectiveDecimalMark(), t as LockedTool)
          return (t as { capturesKey(key: string): boolean }).capturesKey(toolKey)
        }
        return 'capturingInput' in t && (t as { capturingInput(): boolean }).capturingInput()
      }
      // 3D Text (docs/design/3d-text.md): the dialog resolves parameters and
      // lays out the glyph run app-side, then hands the result here to arm
      // a one-shot TextPlaceTool — mirrors `makeFollowMeTool`'s group/face
      // context wiring, but reached imperatively (from App.tsx's dialog
      // handoff) rather than through the named-tool `switchToolRef` switch,
      // since 3D Text has no rail slot (design doc: Draw menu + palette
      // only).
      // A placement takes the pointer, so a camera or walkthrough tool is left
      // first: its drag binding and disabled orbit controls would otherwise
      // stay behind, and the rail would keep naming it.
      function leaveCameraToolForPlacement(): void {
        // oxlint-disable-next-line lingui/no-unlocalized-strings -- a tool id
        if (CAMERA_HANDOFF_TOOL_NAMES.has(lastAppliedToolNameRef.current ?? '')) switchToolRef.current?.('Select')
      }
      function placementArmed(): boolean {
        const tool = toolController.activeTool
        return tool instanceof LibraryPlaceTool || tool instanceof PlaceImageTool || tool instanceof TextPlaceTool
      }
      function armLibraryPlacement(
        placement: LibraryPlacement,
        onDone?: (placed: boolean) => void,
      ): void {
        leaveCameraToolForPlacement()
        const tool = new LibraryPlaceTool(
          wasmScene,
          previewGroup,
          placement,
          (result) => {
            handleSceneRefresh()
            const refs: NodeRef[] = result.rootKinds.map((k, i) => ({
              kind: k === 0 ? 'object' : k === 1 ? 'group' : 'instance',
              id: result.rootIds[i],
            }))
            // A clipboard paste's drawing: the pasted shapes, found again by
            // geometry (v1.5 decisions D3).
            if (result.drawn.length > 0) {
              sceneRenderer.refreshAllSketches()
              refs.push(...pastedDrawingRefs(wasmScene, result.drawn))
            }
            if (refs.length === 1) onSelectRef.current?.(refs[0], 'replace')
            else if (refs.length > 1) onSelectManyRef.current?.(refs, 'replace')
            // v1 scope, reported honestly: loose sketches/annotations in a
            // model item are not carried by the insert.
            const skipped = result.worldSketchesSkipped + result.annotationsSkipped
            if (skipped > 0) {
              handleToast(
                plural(skipped, {
                  one: 'Inserted without # loose sketch/annotation element — library inserts carry solids, components, and guides.',
                  other: 'Inserted without # loose sketch/annotation elements — library inserts carry solids, components, and guides.',
                }),
              )
            }
          },
          (placed, byUser) => {
            // A ToolController takeover means another tool is already
            // arriving — restoring Select then would clobber it (see
            // LibraryPlaceTool's OnDone doc).
            if (byUser) {
              toolController.resetToSelect()
              renderer.domElement.style.cursor = 'default'
              // Sync the APP's tool state too (the Zoom Window one-shot
              // contract): without this, a placement armed while a rail
              // tool was active leaves the rail highlighting a tool the
              // controller no longer runs — and clicking that same rail
              // row again would no-op (adversarial review S12).
              onToolRevertedRef.current?.()
            }
            onDone?.(placed)
          },
          handleToast,
        )
        toolController.setTool(tool)
        // oxlint-disable-next-line lingui/no-unlocalized-strings -- tool names are identifiers
        renderer.domElement.style.cursor = cursorFor('Move')
        scheduleRender()
      }

      function armImagePlacement(
        placement: Omit<ImagePlacement, 'texture'>,
        at?: { clientX: number; clientY: number },
        onDone?: (placed: boolean) => void,
      ): void {
        // A picture with nothing in it to show is refused now, in the words
        // the placement would use, rather than after the two clicks. A header
        // that cannot be read is the caller's to refuse (`imageInfo.ts`); this
        // asks what is behind a readable one.
        if (readImageInfo(placement.bytes).ok) {
          try {
            wasmScene.check_image(placement.bytes)
          } catch (err: unknown) {
            const code = parseKernelErrorCode(err)
            const rawMsg = err instanceof Error ? err.message : String(err)
            handleToast(kernelErrorMessage(code ?? 'Unknown', rawMsg), code ?? undefined)
            onDone?.(false)
            return
          }
        }
        leaveCameraToolForPlacement()
        // The ghost's picture: decoded by the browser (EXIF orientation
        // applied, as `imageInfo.ts` and the kernel measure it), sRGB like
        // the renderer's own textures.
        const url = URL.createObjectURL(
          new Blob([new Uint8Array(placement.bytes)], { type: placement.format === 1 ? 'image/jpeg' : 'image/png' }),
        )
        const texture = new THREE.TextureLoader().load(
          url,
          () => { URL.revokeObjectURL(url); scheduleRender() },
          undefined,
          () => URL.revokeObjectURL(url),
        )
        texture.colorSpace = THREE.SRGBColorSpace
        const tool = new PlaceImageTool(
          wasmScene,
          previewGroup,
          { ...placement, texture },
          (result) => {
            handleSceneRefresh()
            onSelectRef.current?.({ kind: 'instance', id: result.instance }, 'replace')
          },
          (placed, byUser) => {
            // As armLibraryPlacement: a takeover means another tool is
            // already arriving, so only a user finish restores Select.
            if (byUser) {
              toolController.resetToSelect()
              renderer.domElement.style.cursor = 'default'
              onToolRevertedRef.current?.()
            }
            onDone?.(placed)
          },
          handleToast,
          (text, opts) => { onMeasurementRef.current?.(text, opts) },
        )
        toolController.setTool(tool)
        // oxlint-disable-next-line lingui/no-unlocalized-strings -- ToolName identifier
        renderer.domElement.style.cursor = cursorFor('Rectangle')
        if (at !== undefined) {
          const [ndcX, ndcY] = pointerToNDC({ clientX: at.clientX, clientY: at.clientY } as MouseEvent, renderer.domElement)
          tool.onPointerMove(null, makeWorldRay(ndcX, ndcY, camera))
        }
        scheduleRender()
      }

      function armTextPlacement(placement: TextPlacement): void {
        leaveCameraToolForPlacement()
        const tool = new TextPlaceTool(
          wasmScene,
          previewGroup,
          placement,
          (instanceId) => {
            handleSceneRefresh()
            sceneRenderer.refreshAllSketches()
            onSelectRef.current?.({ kind: 'instance', id: instanceId }, 'replace')
          },
          handleToast,
          () => {
            toolController.resetToSelect()
            // oxlint-disable-next-line lingui/no-unlocalized-strings -- CSS cursor keyword
            renderer.domElement.style.cursor = 'default'
            onToolRevertedRef.current?.()
          },
        )
        applyEditContext(tool, computeEditContext(wasmScene, activeContextRef.current))
        tool.setFaceEligibility(faceDrawEligible)
        toolController.setTool(tool)
      }

      apiRefRef.current.current = { refreshSelectionColors: () => { sceneRenderer.refreshSelectionColors(); scheduleRender() }, runBoolean, operandTriangles, runGroup, runUngroup, runReparent, runDelete, runMakeComponent, runPlaceInstance, runExplodeInstance, runMakeUnique, runFlipAlong, runOpenExplodeSession, runOpenExplodeSessionOrFallback: openExplodeSessionOrFallback, runCloseExplodeSession, explodeSessionInstance: () => explodeSessionInstanceRef.current, runOpenGroupSession, runCloseGroupSession, runCloseInnermostSession, sessionStack: () => [...sessionStackRef.current], sessionMembers: () => (sessionDirectMembersRef.current === null ? null : [...sessionDirectMembersRef.current]), hasArmedGesture: () => toolHasArmedGesture(toolController.activeTool), settleForContextChange: () => toolController.activeTool.settleForContextChange?.() ?? false, confirmPendingRescale, cancelPendingRescale, notifyLoaded, refreshScene, refreshSketches, refreshSessionScope, syncMaterialOpacity, isCapturingInput, documentChanged: () => { toolController.activeTool.onDocumentChanged?.(); reportToolHint() }, runUndo, runRedo, zoomExtents, zoomToWorldBounds, setHealthOverlay, setStandardView, setViewDirection, orbitDrag, endOrbitDrag, orbitBlocked, subscribeCameraOrientation, setCamera, captureFrame, renderPrintPages, getPrintView, computePrintExtent, getSelectedIds: () => sceneRenderer.getSelectedIds(), getHiddenIds: () => ({ objects: [...baseHidden.objects], instances: [...baseHidden.instances] }), getEffectiveHiddenIds, isolate, clearIsolation, setFramingInset: (rightPx: number, leftPx = 0) => { framingInset = { left: leftPx, right: rightPx } }, refreshIsolation, getIsolation: () => {
        const isolation = isolationCtl.state()
        return isolation === null ? null : [...isolation.targets]
      }, collectAnnotationDrawing: () => sceneRenderer.collectAnnotationDrawing(), worldToScreen: worldToScreenPx, getDrawPlaneCue: () => drawPlaneCueLayer.current, getFaceCue: () => faceCueLayer.current, getDrawPlaneState, pipClick, pipEnabled, pipWillRelease, subscribeDrawPlaneState, getHoverHighlight: () => sceneRenderer.getHoverHighlight(), rayAtCanvasPoint, frameCount: () => renderScheduler.frameCount, getCamera, getCameraState, applyCameraState, tweenCameraState, cancelCameraTween, setSectionPlane, setHomeFraming, setUpright, goHomeView, setHidden, selectAll, invertSelection, setAxesVisible, setPartAxesVisible, setRealisticMaterials, getPartAxesInfo, setGridVisible, setViewStyle, getBackdropInfo, setRenderMode, getRenderMode: () => sceneRenderer.getRenderMode(), setGuidesVisible, setTangentEdgesVisible, getTangentEdgeInfo: () => sceneRenderer.getTangentEdgeInfo(), getWorldBatchInfo: () => sceneRenderer.getWorldBatchInfo(), deleteAllGuides, resetAxes, commitAnnotationEditorText, cancelAnnotationEditor, getAnnotationLabel, getInstanceRenderedInherited: (id: bigint) => sceneRenderer.debugInstanceInherited(id), getAnnotationTextWorldPosition, toggleSectionActive, getSectionState, getSectionRenderInfo, exportGlb, exportStl, export3mf, exportUsdz, toggleProjection, getProjection: () => rig.projection, setFov, armTextPlacement, armLibraryPlacement, armImagePlacement, placementArmed, clearSnapHold: () => snapService.clearHold(), setFlyLatched, toggleFlyLatched: () => setFlyLatched(!flyLatched), getFlyState: () => ({ ...flyState }) }
      apiRefRef.current.current.getCageOverlayInfo = () => sceneRenderer.getCageOverlayInfo()
    }

    // ------------------------------------------------------------------ tool factories (Viewport-local tools)
    // Registered tools' refresh after a commit that touched objects,
    // instances, or components (Shell, Project, Eraser's crease).
    function refreshTouched(touched: TouchedIds): void {
      handleSceneRefresh({
        objectIds: touched.objectIds,
        instanceIds: touched.instanceIds,
        componentIds: touched.componentIds,
      })
      sceneRenderer.refreshAllSketches()
      sceneRenderer.refreshGuides()
      scheduleRender()
    }

    // ------------------------------------------------------------------ tool registrations
    // The tools in `tools/registrations/` are built from this explicit
    // context rather than from closures over this effect: a registration can
    // only reach what is listed on `ToolContext`.
    const toolContext: ToolContext = {
      scene: wasmScene,
      previewGroup,
      objectsGroup: sceneRenderer.objectsGroup,
      getInstanceGroup: (id) => sceneRenderer.getInstanceGroup(id),
      selection: () => [...selectedIdsRef.current],
      select: (node) => { onSelectRef.current?.(node, 'replace') },
      refreshScene: handleSceneRefresh,
      refreshTouched,
      refreshSketches: () => { sceneRenderer.refreshAllSketches() },
      refreshGuides: () => { sceneRenderer.refreshGuides() },
      documentChanged: () => { onDocumentChangedRef.current?.() },
      sharedShapeEdited: (instance) => { onSharedShapeEditRef.current?.(instance) },
      scheduleRender,
      reportToolHint,
      reportHoverHint: () => {
        // Not over a hidden tip (orbit, a press in flight): that one is stale.
        if (!pointerInsideCanvas || tipHiddenForButton) return
        publishSnapCues(lastPublishedSnap, toolController.activeTool)
      },
      toast: handleToast,
      measurement: (text, opts) => { onMeasurementRef.current?.(text, opts) },
      busy: (message, work) => {
        const run = onBusyRef.current
        if (run === undefined) {
          work()
          return true
        }
        return run(message, work)
      },
      // Scope to the current editing context (component-edit-parity.md phase
      // A1 — the single channel every tool consults).
      scopeToEditContext: (tool) => { applyEditContext(tool, computeEditContext(wasmScene, activeContextRef.current)) },
      faceEligibility: faceDrawEligible,
      closedGroupFace: (object) =>
        closedGroupFace(wasmScene, object, activeContextRef.current, sessionScopeFor(activeContextRef.current)),
      pushPullEligibility: pushPullEligible,
      resolveSelectable: (snap, ray) => resolveSelectableRef(snap, ray, selectionDeps()),
      selectClickAt,
      strokeSampleAt,
      snapAtPixel,
      addToSelection: (item) => {
        onSelectManyRef.current?.([item], 'add')
        scheduleRender()
      },
      clearSelection: () => {
        onSelectManyRef.current?.([], 'replace')
        scheduleRender()
      },
      deleteItems: (nodes, guides, annotations) => { runDelete(nodes, guides, annotations) },
      acquireTransformTargets,
      setToolCursor: (name, badge) => { renderer.domElement.style.cursor = cursorFor(name, badge) },
      isActiveTool: (tool) => toolController.activeTool === tool,
      polygonSides: {
        get: () => polygonSidesRef.current,
        set: (sides) => { polygonSidesRef.current = sides },
      },
      faceMask: {
        set: (objectId, faceIds, maxTriangles) => sceneRenderer.setFaceMask(objectId, faceIds, maxTriangles),
        clear: (objectId) => { sceneRenderer.clearFaceMask(objectId) },
      },
    }
    // Each registered tool instance maps back to its registration, so the
    // input handlers below reach a tool's hooks by the instance that is
    // actually active (a drag-move handoff replaces it without a switch).
    const registrationOfTool = new WeakMap<Tool, ToolRegistration>()
    /** The registration of the tool currently receiving input, if any. */
    function activeRegistration(): { reg: ToolRegistration; tool: Tool } | null {
      const tool = toolController.activeTool
      const reg = registrationOfTool.get(tool)
      return reg === undefined ? null : { reg, tool }
    }
    /** Build and activate a registered tool. False when `name` has none. */
    function activateRegisteredTool(name: string): boolean {
      const reg = toolRegistration(name)
      if (reg === undefined) return false
      const tool = reg.create(toolContext)
      registrationOfTool.set(tool, reg)
      toolController.setTool(tool)
      reg.onActivate?.(tool, toolContext)
      return true
    }
    /** Let the outgoing registered tool release what it holds. */
    function disposeActiveRegisteredTool(): void {
      const active = activeRegistration()
      if (active !== null) active.reg.dispose?.(active.tool)
    }

    function makePaintTool(): PaintTool {
      const tool = new PaintTool(
        wasmScene,
        // Targeted refresh: only the painted object rebuilds. Painting a def
        // member (instanced geometry) invalidates all its placements via
        // refreshTouched's member-cache path.
        (objectId) => {
          handleSceneRefresh({ objectIds: [objectId] })
        },
        handleToast,
        // Alt-click sample: lift the sampled id to the parent, which makes it
        // current — the palette selection follows, same as picking a swatch.
        (id) => {
          onSampleMaterialRef.current?.(id)
        },
        // Shift/Ctrl+Shift replace-everywhere commit: an object-scoped
        // replace is confined to the clicked object (targeted refresh, same
        // reach as a single paint); a document-wide one can touch an
        // unbounded set of objects, so it falls back to the full rebuild
        // (the same posture structural ops without a clean touched-set use).
        (scope, objectId) => {
          if (scope === 'object') {
            handleSceneRefresh({ objectIds: [objectId] })
          } else {
            handleSceneRefresh()
          }
        },
        // The open editing frames: a placement being edited paints face by
        // face, not as a whole. That includes one edited through its
        // placement, which no session holds.
        () => [...sessionStackRef.current, ...activeContextRef.current],
        // A painted placement: only the world placements drawing it re-key
        // on the new material (every outer one, for a nested placement). A
        // painted linked copy also names its set, whose shared solid may
        // have handed its base to the copies.
        (instanceIds, componentIds) => {
          handleSceneRefresh(instancePaintRefresh(instanceIds, componentIds))
        },
        // Outline the placement a click would paint.
        (instanceId) => {
          sceneRenderer.setHoveredInstance(instanceId)
        },
        // Whole-selection fill: every filled solid rebuilds (a component's
        // members rebuild every copy through the member cache).
        (objectIds) => {
          handleSceneRefresh({ objectIds })
        },
      )
      tool.setSelectionFill(paintFillForClick)
      tool.setOnLinkedPaint((paint) => { onLinkedPaintRef.current?.(paint) })
      return tool
    }

    /**
     * A plain Paint click on something selected paints the whole selection
     * (SketchUp parity). The click counts as "on the selection" when the
     * picked solid resolves, in the current context, to a selected node.
     * A component placement carries its own material (`set_instance_material`),
     * so a selected placement is painted as a placement: its copies and the
     * definition's members keep their look. Solids and groups' solids get a
     * whole-solid fill (RPT-1).
     */
    function paintFillForClick(pickedObject: bigint, pickedInstance: bigint | undefined): PaintFillPlan | null {
      const selected = selectedIdsRef.current
      if (selected.length === 0) return null
      const node = resolvePickToSelectable(
        wasmScene, pickedObject, activeContextRef.current, pickedInstance, sessionScopeFor(activeContextRef.current),
      )
      if (node === null) return null
      const selectedKeys = new Set(selected.map(nodeKey))
      if (!selectedKeys.has(nodeKey(node))) return null
      const objects = new Set<bigint>()
      const instances = new Set<bigint>()
      for (const ref of selected) {
        if (ref.kind !== 'object' && ref.kind !== 'group' && ref.kind !== 'instance') continue
        const leaves = visibleLeaves(ref)
        if (leaves === null) continue
        for (const o of leaves.leafObjects) objects.add(o)
        for (const i of leaves.leafInstances) instances.add(i)
      }
      if (objects.size === 0 && instances.size === 0) return null
      return { objects: [...objects], instances: [...instances], message: null }
    }

    function makePositionTextureTool(): PositionTextureTool {
      const tool = new PositionTextureTool(
        wasmScene,
        previewGroup,
        // Live preview only — patches the already-rendered `uv` buffer in
        // place (paint-tool design §3); no document mutation, no refresh.
        (object, face, frame) => {
          sceneRenderer.previewFaceUv(object, face, frame)
        },
        // Commit: one kernel call already landed by the time this fires —
        // targeted refresh re-tessellates just the positioned object, same
        // reach as a single paint_face.
        (objectId) => {
          handleSceneRefresh({ objectIds: [objectId] })
        },
        handleToast,
        // Typed-precision readout while a pin is grabbed (paint-tool design
        // §3 addendum; paint-playtest2 §1) — same status-bar measurement
        // callback every other typed-VCB tool feeds.
        (text, opts) => { onMeasurementRef.current?.(text, opts) },
      )
      // Scope the tool to the current editing context (paint-playtest2 §2):
      // positioning an instanced face requires being INSIDE the component,
      // since `set_face_uv_frame` on a member changes every placement of
      // that definition. Same channel every other face tool uses — Paint
      // itself is deliberately NOT wired this way in this round (its own
      // out-of-context scoping is a separate design question).
      applyEditContext(tool, computeEditContext(wasmScene, activeContextRef.current))
      tool.setFaceEligibility(faceDrawEligible)
      return tool
    }

    // The cursor badge says what a copy would be NOW: when "Copies are
    // linked" flips while Move or Rotate is armed, re-badge from the tool's
    // own copy state.
    const unsubscribeCopiesLinked = subscribeCopiesLinked(() => {
      const active = toolController.activeTool
      if (active instanceof MoveTool || active instanceof RotateTool || active instanceof FlipTool) {
        // oxlint-disable-next-line lingui/no-unlocalized-strings -- tool names are identifiers
        renderer.domElement.style.cursor = cursorFor(active.name, copyBadgeText(active.currentCopyState(), getCopiesLinked()))
      }
    })

    /** Select what a transform landed on: its nodes, and the guides it
     *  carried (moved, or their copies), redrawn first. */
    function selectLanded(nodes: NodeRef[], guides: readonly bigint[]): void {
      if (guides.length > 0) {
        sceneRenderer.refreshGuides()
        onSelectManyRef.current?.([...nodes, ...guides.map((id) => ({ kind: 'guide' as const, id }))], 'replace')
      } else if (nodes.length === 1) {
        onSelectRef.current?.(nodes[0], 'replace')
      } else {
        onSelectManyRef.current?.(nodes, 'replace')
      }
    }

    function makeMoveTool(selection?: NodeRef[], guides: readonly bigint[] = []): MoveTool {
      const tool = new MoveTool(
        wasmScene,
        previewGroup,
        sceneRenderer.objectsGroup,
        selection ?? [...selectedIdsRef.current],
        (nodes, guides) => {
          // A linked copy wraps its loose source as a set, which removes a
          // world node: refresh everything, not just the copies.
          handleSceneRefresh(tool.takeLinkedWraps().length > 0 ? undefined : touchedForNodes(nodes))
          // A sketch move bakes new vertex positions; rebuild sketch buffers so
          // the lines follow (objects refresh via handleSceneRefresh; sketches
          // do not). Mirrors the boolean/undo refresh pairing.
          sceneRenderer.refreshAllSketches()
          // Select the committed nodes — for a copy these are the fresh
          // clones, so a follow-up move chains off the new copies.
          selectLanded(nodes, guides)
        },
        handleToast,
        (text, opts) => { onMeasurementRef.current?.(text, opts) },
        (id: bigint) => sceneRenderer.getInstanceGroup(id),
        // Durable copy toggle → badge the Move cursor with a `+` (the same
        // cursorFor pipeline the tool-switch cursor uses).
        (state) => {
          // oxlint-disable-next-line lingui/no-unlocalized-strings -- tool names are identifiers
          renderer.domElement.style.cursor = cursorFor('Move', copyBadgeText(state, getCopiesLinked()))
        },
        // ×N / /N array re-resolve: the previous copies were scene-undone
        // before the new set landed, so a targeted refresh isn't enough —
        // rebuild fully so the retracted meshes vanish too.
        (nodes, guides) => {
          handleSceneRefresh()
          sceneRenderer.refreshAllSketches()
          selectLanded(nodes, guides)
        },
      )
      tool.setSelectionAcquirer(acquireTransformTargets, releaseTransformTargets)
      // A guide is a Move target too. A drag-move hands over nodes and the
      // guides they carry, never a lone guide, so only a plain tool switch
      // carries the selected one in.
      if (selection === undefined) tool.setGuideTarget(selectedGuideRef.current)
      tool.setCarriedGuides(selection === undefined ? carriedGuidesRef.current : guides)
      tool.setGuideHooks(acquireGuideTarget, landGuideTransform, pickGuideTarget)
      // A click on a point of the drawing with nothing selected moves just
      // that point (vertexDrag.ts), refreshed as Edit Vertex refreshes.
      tool.setVertexHooks(refreshAfterVertexMove)
      applyEditContext(tool, computeEditContext(wasmScene, activeContextRef.current))
      return tool
    }

    /**
     * Threshold crossed on a Select-tool drag that started on a movable node:
     * hand the rest of the gesture to a one-shot Move tool. The press point
     * becomes the Move base point (snapped through the same resolve a Move
     * click gets), so the drag continues seamlessly with full inference,
     * axis locks, Alt-copy, and VCB entry; pointerup commits (see
     * onPointerUp) and the tool springs back to Select.
     */
    function beginDragMove(dm: DragMove): void {
      // Select what's about to move so the highlight + dock follow the drag.
      if (dm.guides.length > 0) {
        onSelectManyRef.current?.([...dm.nodes, ...dm.guides.map((id) => ({ kind: 'guide' as const, id }))], 'replace')
      } else if (dm.nodes.length === 1) {
        onSelectRef.current?.(dm.nodes[0], 'replace')
      } else {
        onSelectManyRef.current?.(dm.nodes, 'replace')
      }
      // A tool switch that bypasses switchToolRef (this one) still needs the
      // same mid-hold-tap reset — see switchToolRef's comment above.
      ctrlTap.reset()
      modeModifierTap.reset()
      multiClick.reset()
      const tool = makeMoveTool(dm.nodes, dm.guides)
      toolController.setTool(tool)
      // oxlint-disable-next-line lingui/no-unlocalized-strings -- tool names are identifiers
      renderer.domElement.style.cursor = cursorFor('Move')
      const { snap } = snapService.resolve(dm.pressRay, el.clientHeight, apertureBasis())
      tool.onPointerDown(snap, dm.pressRay)
      scheduleRender()
    }

    function makeRotateTool(): RotateTool {
      const tool = new RotateTool(
        wasmScene,
        previewGroup,
        sceneRenderer.objectsGroup,
        [...selectedIdsRef.current],
        (nodes, guides) => {
          handleSceneRefresh(tool.takeLinkedWraps().length > 0 ? undefined : touchedForNodes(nodes))
          // Rebuild sketch buffers so a rotated sketch's lines follow (see
          // makeMoveTool).
          sceneRenderer.refreshAllSketches()
          // Select the committed nodes — for a copy these are the fresh
          // clones, so a follow-up rotation chains off the new copies (see
          // makeMoveTool).
          selectLanded(nodes, guides)
        },
        handleToast,
        (id: bigint) => sceneRenderer.getInstanceGroup(id),
        (text, opts) => { onMeasurementRef.current?.(text, opts) },
        // Durable copy toggle → badge the Rotate cursor with a `+` (see
        // makeMoveTool).
        (state) => {
          // oxlint-disable-next-line lingui/no-unlocalized-strings -- tool names are identifiers
          renderer.domElement.style.cursor = cursorFor('Rotate', copyBadgeText(state, getCopiesLinked()))
        },
        // ×N / /N array re-resolve: full scene refresh, same reasoning as
        // makeMoveTool's onArrayCommit.
        (nodes, guides) => {
          handleSceneRefresh()
          sceneRenderer.refreshAllSketches()
          selectLanded(nodes, guides)
        },
      )
      tool.setSelectionAcquirer(acquireTransformTargets, releaseTransformTargets)
      tool.setGuideTarget(selectedGuideRef.current)
      tool.setCarriedGuides(carriedGuidesRef.current)
      tool.setGuideHooks(acquireGuideTarget, landGuideTransform)
      applyEditContext(tool, computeEditContext(wasmScene, activeContextRef.current))
      return tool
    }

    function makeScaleTool(): ScaleTool {
      const tool = new ScaleTool(
        wasmScene,
        previewGroup,
        sceneRenderer.objectsGroup,
        [...selectedIdsRef.current],
        (nodes, guides) => {
          handleSceneRefresh(touchedForNodes(nodes))
          // Rebuild sketch buffers so a scaled sketch's lines follow (see
          // makeMoveTool).
          sceneRenderer.refreshAllSketches()
          // Select the committed nodes: a scaled drawn shape is re-found by
          // its new geometry, so the old ref no longer names it and the
          // selection would otherwise be pruned to nothing.
          if (nodes.length > 0 || guides.length > 0) selectLanded(nodes, guides)
        },
        handleToast,
        (id: bigint) => sceneRenderer.getInstanceGroup(id),
        (text, opts) => { onMeasurementRef.current?.(text, opts) },
      )
      tool.setSelectionAcquirer(acquireTransformTargets, releaseTransformTargets)
      tool.setSelectedGuides(selectedGuidesRef.current)
      applyEditContext(tool, computeEditContext(wasmScene, activeContextRef.current))
      return tool
    }

    function makeFlipTool(): FlipTool {
      const tool = new FlipTool(
        wasmScene,
        previewGroup,
        sceneRenderer.objectsGroup,
        [...selectedIdsRef.current],
        (nodes, fullRefresh, guides) => {
          // A linked copy wraps its loose originals as sets, which removes
          // world nodes: rebuild everything, not just the flipped nodes.
          handleSceneRefresh(fullRefresh ? undefined : touchedForNodes(nodes))
          sceneRenderer.refreshAllSketches()
          selectLanded(nodes, guides)
        },
        handleToast,
        (id: bigint) => sceneRenderer.getInstanceGroup(id),
        (state) => {
          // oxlint-disable-next-line lingui/no-unlocalized-strings -- tool names are identifiers
          renderer.domElement.style.cursor = cursorFor('Flip', copyBadgeText(state, getCopiesLinked()))
        },
      )
      tool.setSelectionAcquirer(acquireTransformTargets)
      tool.setSelectedGuides(selectedGuidesRef.current)
      tool.setFaceEligibility(flipFaceEligible)
      applyEditContext(tool, computeEditContext(wasmScene, activeContextRef.current))
      return tool
    }

    function makeTapeMeasureTool(): TapeMeasureTool {
      const tool = new TapeMeasureTool(
        wasmScene,
        previewGroup,
        () => {
          onGuidePlacedRef.current?.()
          sceneRenderer.refreshGuides()
          onDocumentChangedRef.current?.()
          scheduleRender()
        },
        handleToast,
        // Tape Measure is the ONLY tool whose readout persists after a
        // commit (tape-measure-rework part 1) — forward the `frozen` flag
        // its own `OnMeasurement` type now carries; every other tool below
        // still passes just `text`, which leaves `frozen` `undefined` (and
        // so falsy) on their calls, unchanged.
        (text, opts) => { onMeasurementRef.current?.(text, opts) },
        // Resize-the-model arm (design tool-parity §3): bubble up to the
        // parent, which renders the confirmation modal and resolves it via
        // ViewportApi.confirmPendingRescale/cancelPendingRescale below.
        (info) => { onRescaleArmedRef.current?.(info) },
        // A confirmed WHOLE-MODEL rescale bakes into every object, sketch,
        // guide, and instance pose — a full refresh, unlike the guide-only
        // commit above — AND leaves every view-side world-length quantity
        // framing the OLD scale; re-scale all of it by the same factor about
        // the same world-origin pivot so the view reads as unchanged (see
        // `applyRescaleToView`'s doc comment). A SCOPED (in-session)
        // rescale only touches geometry inside the open session — the world
        // outside it, camera included, is unchanged in size, so
        // `applyRescaleToView` must NOT run (group-session.md's "Tape
        // Measure scoped rescale"); the scene still needs a full refresh,
        // since the session's contents did change.
        (factor: number, scoped: boolean) => {
          if (!scoped) applyRescaleToView(factor)
          handleSceneRefresh()
          sceneRenderer.refreshAllSketches()
          sceneRenderer.refreshGuides()
        },
        // Measure-only mode (shop-mode playtest finding 2, CRITICAL) — see
        // `TapeMeasureTool`'s `_measureOnly` doc. `false` for the editor
        // (readOnly's own default), so this call is unchanged there.
        readOnlyRef.current,
        // Gesture-point markers (shop-mode playtest finding 3) — undefined
        // for the editor (nothing there passes `onTapeMeasurePoints`), which
        // `TapeMeasureTool`'s own constructor default (a no-op) absorbs.
        onTapeMeasurePointsRef.current === undefined
          ? undefined
          : (points) => onTapeMeasurePointsRef.current?.(points),
        () => { onRescaleDismissedRef.current?.() },
      )
      applyEditContext(tool, computeEditContext(wasmScene, activeContextRef.current))
      // Finding 6 (group-session.md): `refreshSessionScope` pushes fresh
      // scope only while ITS OWN triggers fire (open/close/commit/undo); a
      // tool switch INTO Tape Measure while a session is already open is
      // not one of those, so push the current scope here too — mirrors
      // `applyEditContext` just above.
      tool.setSessionScope(sessionScopeForTapeMeasure())
      return tool
    }

    function makeProtractorTool(): ProtractorTool {
      return new ProtractorTool(
        wasmScene,
        previewGroup,
        () => {
          sceneRenderer.refreshGuides()
          onDocumentChangedRef.current?.()
          scheduleRender()
        },
        handleToast,
        (text, opts) => { onMeasurementRef.current?.(text, opts) },
      )
    }

    function makeDimensionTool(): DimensionTool {
      return new DimensionTool(
        wasmScene,
        previewGroup,
        () => {
          sceneRenderer.refreshAnnotations()
          onDocumentChangedRef.current?.()
          scheduleRender()
        },
        handleToast,
        (text, opts) => { onMeasurementRef.current?.(text, opts) },
      )
    }

    function makeTextTool(): TextTool {
      return new TextTool(previewGroup, (leader: PlacedLeader) => {
        pendingAnnotationEdit = { kind: 'new-leader', leader }
        const end: V3 = [
          leader.anchorPoint[0] + leader.offset[0],
          leader.anchorPoint[1] + leader.offset[1],
          leader.anchorPoint[2] + leader.offset[2],
        ]
        const p = worldToPixels(new THREE.Vector3(end[0], end[1], end[2]))
        onOpenAnnotationEditorRef.current?.({
          id: null,
          screenX: p.x,
          screenY: p.y,
          initialText: '',
          placeholder: t`Leader text…`,
        })
      }, wasmScene)
    }

    function makeSliceTool(): SliceTool {
      const tool = new SliceTool(
        wasmScene,
        previewGroup,
        // A slice consumes the source object and yields two new ones; refresh
        // the scene and select the returned (positive) piece so highlight lands
        // on live geometry, mirroring how runBoolean reports its result.
        (objectId: bigint, placement?: bigint) => {
          handleSceneRefresh()
          sceneRenderer.refreshGuides()
          onSelectRef.current?.(
            placement !== undefined ? { kind: 'instance', id: placement } : { kind: 'object', id: objectId },
            'replace',
          )
        },
        handleToast,
        (text, opts) => { onMeasurementRef.current?.(text, opts) },
      )
      applyEditContext(tool, computeEditContext(wasmScene, activeContextRef.current))
      tool.setFaceEligibility(faceDrawEligible)
      tool.setPlacementEligibility(slicePlacementEligible)
      return tool
    }

    function makeSectionPlaneTool(): SectionPlaneTool {
      return new SectionPlaneTool(
        wasmScene,
        previewGroup,
        () => sectionManager.current,
        // A live read of the CACHED coverage rectangle — cheap (a field
        // read, no scene-graph walk) and always in sync with whatever the
        // widget last resized to, unlike a construction-time snapshot (see
        // SectionPlaneTool's doc comment on `getWidgetCoverage`).
        () => sceneRenderer.currentSectionWidgetCoverage(),
        // Place (or replace) — becomes the active section; the tool STAYS
        // active (no spring-back to Select) so the user can immediately
        // sweep, toggle, or delete the section they just placed. Springing
        // back to Select here would desync App's `activeTool` state (the
        // internal switchToolRef updates the viewport toolController + status
        // bar but not the React tool state), leaving the rail showing Section
        // Plane while Select is really active — which routed Delete to a
        // destructive kernel delete of the document selection. Keeping the
        // tool active is also the better inspect-tool UX (place, then sweep).
        (origin, normal) => {
          sectionManager.place(origin, normal)
          sceneRenderer.setSectionPlane(sectionManager.current)
          onSectionChangedRef.current?.()
          scheduleRender()
        },
        // Live widget-drag preview — cheap, in-place, no material rebuild.
        // Never notifies onSectionChanged: existence/active never change
        // during a pure offset sweep, only origin (see
        // SceneRenderer.updateSectionPlaneOffset's doc comment).
        (plane) => {
          sceneRenderer.updateSectionPlaneOffset(plane)
          scheduleRender()
        },
        // Offset committed (second click or typed Enter) — persist it and
        // stay in this tool (sweeping is "the primary inspection gesture",
        // meant to be repeated — DESIGN §1).
        (plane) => {
          sectionManager.setPlane(plane)
          sceneRenderer.setSectionPlane(sectionManager.current)
          onSectionChangedRef.current?.()
          scheduleRender()
        },
        // Plain click on the widget — toggle active (SketchUp's "Active Cut").
        () => {
          sectionManager.toggleActive()
          sceneRenderer.setSectionPlane(sectionManager.current)
          onSectionChangedRef.current?.()
          scheduleRender()
        },
        // Delete — the model returns to whole.
        () => {
          sectionManager.delete()
          sceneRenderer.setSectionPlane(null)
          onSectionChangedRef.current?.()
          scheduleRender()
        },
        // Esc / tool-switch mid-drag — revert the live preview to whatever
        // is still committed in sectionManager (the drag never wrote there).
        // No onSectionChanged notify: this reverts to the ALREADY-committed
        // plane, so existence/active can't have changed from what the menu
        // check state last reflected.
        () => {
          sceneRenderer.setSectionPlane(sectionManager.current)
          scheduleRender()
        },
        handleToast,
        (text, opts) => { onMeasurementRef.current?.(text, opts) },
      )
    }

    // ------------------------------------------------------------------ walkthrough camera tools (camera.md §4)
    // The first REAL camera Tool classes (Orbit/Pan/Zoom stay OrbitControls
    // `mouseButtons` remaps, above). All three mutate `camera` (whichever of
    // `rig.perspective`/`rig.orthographic` is active) directly while
    // OrbitControls sits fully DISABLED (see the switch-case wiring below) —
    // `applyWalkthroughPose` is their single shared write path, syncing the
    // currently-INACTIVE rig camera too so a projection toggle mid-walkthrough
    // (or right after exiting) starts from this pose, not a stale one.
    const walkthroughForwardV = new THREE.Vector3()
    function currentEye(): WalkV3 {
      return [camera.position.x, camera.position.y, camera.position.z]
    }
    function currentForward(): WalkV3 {
      camera.getWorldDirection(walkthroughForwardV)
      return [walkthroughForwardV.x, walkthroughForwardV.y, walkthroughForwardV.z]
    }
    function applyWalkthroughPose(eye: WalkV3, forward: WalkV3): void {
      camera.position.set(eye[0], eye[1], eye[2])
      camera.up.set(0, 0, 1)
      const target = new THREE.Vector3(eye[0] + forward[0], eye[1] + forward[1], eye[2] + forward[2])
      camera.lookAt(target)
      camera.updateProjectionMatrix()
      rig.syncInactiveCamera(target)
      scheduleRender()
    }

    function makePositionCameraTool(): PositionCameraTool {
      return new PositionCameraTool(
        currentForward,
        () => eyeHeightM,
        (h) => { eyeHeightM = h },
        applyWalkthroughPose,
        // Auto-switch to Look Around (SketchUp behavior, design §4) — routes
        // through the same switchToolRef the menu/palette/rail all use, so
        // App's React tool state (rail highlight, status bar) stays in sync;
        // a raw `toolController.setTool(...)` here would desync it exactly
        // like the SectionPlaneTool doc note above warns against.
        // oxlint-disable-next-line lingui/no-unlocalized-strings -- tool names are identifiers
        () => switchToolRef.current?.('Look Around'),
        // Esc returns to Select (design §4, user guide "viewing.md" — "Esc
        // returns to the Select tool from any of the three"), same as
        // Look Around/Walk below.
        // oxlint-disable-next-line lingui/no-unlocalized-strings -- tool names are identifiers
        () => switchToolRef.current?.('Select'),
        (text, opts) => { onMeasurementRef.current?.(text, opts) },
        (message: string) => { onToastRef.current?.(message) },
      )
    }

    function makeLookAroundTool(): LookAroundTool {
      return new LookAroundTool(
        currentEye,
        currentForward,
        () => eyeHeightM,
        (h) => { eyeHeightM = h },
        applyWalkthroughPose,
        // oxlint-disable-next-line lingui/no-unlocalized-strings -- tool names are identifiers
        () => switchToolRef.current?.('Select'),
        (text, opts) => { onMeasurementRef.current?.(text, opts) },
        (message: string) => { onToastRef.current?.(message) },
      )
    }

    function makeWalkTool(): WalkTool {
      return new WalkTool(
        currentEye,
        currentForward,
        () => eyeHeightM,
        (h) => { eyeHeightM = h },
        applyWalkthroughPose,
        // oxlint-disable-next-line lingui/no-unlocalized-strings -- tool names are identifiers
        () => switchToolRef.current?.('Select'),
        (text, opts) => { onMeasurementRef.current?.(text, opts) },
        (message: string) => { onToastRef.current?.(message) },
      )
    }

    /** A vertex drag bakes new sketch geometry: refresh objects AND rebuild
     *  sketch line buffers (handleSceneRefresh alone does NOT cover sketches
     *  — same pairing as makeMoveTool's sketch branch and undo/redo). Shared
     *  by Edit Vertex and Move's point drag. */
    function refreshAfterVertexMove(): void {
      handleSceneRefresh()
      sceneRenderer.refreshAllSketches()
      onDocumentChangedRef.current?.()
      scheduleRender()
    }

    function makeEditVertexTool(): EditVertexTool {
      const tool = new EditVertexTool(
        wasmScene,
        previewGroup,
        refreshAfterVertexMove,
        handleToast,
        (text, opts) => { onMeasurementRef.current?.(text, opts) },
      )
      applyEditContext(tool, computeEditContext(wasmScene, activeContextRef.current))
      return tool
    }

    function makeAxesTool(): AxesTool {
      return new AxesTool(
        wasmScene,
        previewGroup,
        // A moved frame is an undoable document edit (one `set_axes` step)
        // but touches no geometry — no re-tessellation/refresh beyond the
        // usual document-changed bookkeeping + a render. The origin-axes
        // gizmo and inference both read the frame fresh every frame/query
        // (see the render-loop position/quaternion update, and
        // `getDrawingAxes`), so nothing else needs poking.
        () => {
          onDocumentChangedRef.current?.()
          scheduleRender()
        },
        handleToast,
      )
    }

    // Shift-in-Orbit temporarily swaps to Pan, mirroring SketchUp.
    // Tracked here (not in switchToolRef's closure alone) so the keydown/keyup
    // handlers and the tool switch can all see/clear the same flag.
    let shiftPanActive = false

    // Shift-in-Zoom (camera-playtest2.md §3): cursor-only tracking of
    // "Shift is currently held while a fov drag/wheel is reachable" — mirrors
    // shiftPanActive's own autorepeat-guard shape, kept as a SEPARATE flag
    // (rather than reusing shiftPanActive) since Orbit and Zoom are
    // different tools with independent cursor-swap lifecycles. This never
    // touches `controls.mouseButtons.LEFT` itself — the actual fov-vs-dolly
    // decision for a drag is made once, at pointerdown, by
    // `onFovDragPointerDownCapture`.
    let shiftFovCursorActive = false

    // Position Camera / Look Around / Walk (camera.md §4): unlike every
    // other tool switch, entering one of these fully DISABLES OrbitControls
    // (not just remaps its left button — the walkthrough tools own left-drag
    // outright), and exiting must re-enable it AND re-seed `controls.target`
    // to where the eye ends up looking, so a subsequent orbit orbits around
    // what's actually on screen instead of wherever the target was frozen at
    // before the walkthrough began.
    // oxlint-disable-next-line lingui/no-unlocalized-strings -- tool names are identifiers
    const WALKTHROUGH_TOOL_NAMES = new Set(['Position Camera', 'Look Around', 'Walk'])
    // Fly's engagement flags (docs/design/fly-navigation.md; the Fly block near
    // the end of this effect owns them). Declared here, ahead of the tool
    // switch, because the walkthrough-exit block below must leave
    // OrbitControls alone while a flight owns it.
    let flyHold = false
    let flyLatched = false
    /** Whether a right press pans rather than holds Fly: only with the
     * setting on, and never in a latched flight or in the camera tools that
     * hold the controls themselves. The gate is the tool, not
     * `controls.enabled`, which other gestures also clear. */
    function rightPans(): boolean {
      return getRightButtonPan() && !flyLatched && !WALKTHROUGH_TOOL_NAMES.has(toolController.activeToolName)
    }

    // Switch tool by name
    // The tool whose cursor the canvas currently shows — re-applied when the
    // Show tool pointer setting flips (Settings ▸ View).
    // oxlint-disable-next-line lingui/no-unlocalized-strings -- ToolName identifier
    let lastToolCursorName = 'Select'
    switchToolRef.current = (requestedTool: string) => {
      // The Preview wall's last line (src/preview): a tool this build
      // withholds can never be armed, whoever asks (a stale id, restored
      // state, a script). It becomes Select, and the report below tells the
      // app so. The registration table leaves such a tool out as well.
      const toolName = usableTool(requestedTool)
      // Shop Mode's read-only contract (shop-mode adversarial review,
      // CRITICAL finding 1): this is the ONE choke point every tool switch
      // funnels through — keyboard shortcuts, the command palette, and any
      // future caller alike — so refusing anything outside the read-only
      // allowlist HERE, before a single other line runs, makes every one of
      // those callers safe by construction instead of requiring each to
      // duplicate the check. A silent no-op: `readOnly` Shop Mode has no
      // chrome for a refused switch to report failure through, and the
      // caller (a keydown, a palette-shaped verb) has no error path to
      // handle either — the active tool simply stays what it was.
      if (readOnlyRef.current && !isToolSwitchAllowedUnderReadOnly(toolName)) {
        return
      }
      // Record the requested name on EVERY invocation, before anything else
      // runs — this is the tool-switch guard's comparison source (see
      // `lastAppliedToolNameRef`'s doc comment), not
      // `toolController.activeToolName`, which several branches below
      // deliberately overwrite with 'Select'.
      lastAppliedToolNameRef.current = toolName
      // A tool picked while Select holds a drag ends the drag: neither the
      // threshold nor the release may replace the tool picked here.
      if (dragMove !== null) {
        if (dragMove.active) toolController.activeTool.cancel()
        dragMove = null
      }
      clearHostBuffer()
      // A tool switch always wins over a stale shift-pan state: if the user
      // changes tools while Shift happens to be held, the explicit
      // mouseButtons.LEFT/cursor this switch sets below must not later be
      // clobbered by onShiftKeyUp restoring the *previous* tool's Orbit state.
      shiftPanActive = false
      shiftFovCursorActive = false
      // Any tool switch (even re-selecting the same camera tool) abandons an
      // in-progress Zoom Window drag, an in-progress Shift-fov drag, and a
      // typed-but-uncommitted FOV entry — all per-activation state that must
      // not survive past it. `abortFovDrag` reads the OLD `activeCameraTool`
      // (still 'Zoom' if that's what's being left) to restore MOUSE.DOLLY;
      // the switch below then sets `mouseButtons.LEFT` again per-case
      // regardless, so this is what stops the drag's OWN state (and
      // pointer capture) from lingering, not what decides the new binding.
      abortFovDrag()
      if (zoomWindowDrag !== null) {
        zoomWindowDrag = null
        marqueeOverlay.style.display = 'none'
      }
      zoomWindowActive = false
      cancelFovEntry()
      // Adversarial-review finding 9: a second finger can reach the dock/
      // rail's tool buttons (`switchToolRef`'s callers) while the FIRST
      // finger still holds the canvas mid-loupe — without this, the switch
      // above would leave `loupeState`/`deferredTapDrag` (and, for an
      // `engaged` loupe, `controls.enabled`) stranded pointing at a tool
      // that isn't active anymore, the same "no gesture survives a tool
      // switch" rule `abortFovDrag`/`zoomWindowDrag`/`cancelFovEntry` just
      // above already enforce for their own gestures. A no-op in the editor
      // (`loupeState` is always idle and `deferredTapDrag` always null
      // there — both are readOnly-only state).
      cancelTapeLoupe()
      deferredTapDrag = null
      // Nor does an armed click-drag-release: its release must not reach the
      // NEW tool as a click (the gate also checks the tool), and a touch
      // press's switched-off camera controls come back on.
      endDragCommit()
      // Picking a camera tool (Orbit/Pan/Zoom/Zoom Window) ends a LATCHED
      // flight (review finding): those tools need OrbitControls live, and a
      // flight holds it disabled. A right-button hold is unaffected. Ahead of
      // the walkthrough exit below, which leaves the controls alone while a
      // flight is on.
      if (flyLatched && activeCameraToolForName(toolName) !== null) setFlyLatched(false)
      // Exiting a walkthrough tool (design §4) — see the const's doc above.
      // `dist` MUST be read before `controls.target` is overwritten below:
      // `controls.getDistance()` measures FROM the (still stale, pre-reseed)
      // target, and chaining `.copy(camera.position).addScaledVector(dir,
      // rig.effectiveDistance(controls.getDistance()))` evaluates that inner
      // call only after `.copy()` has already run — by then `controls.target
      // === camera.position` and `getDistance()` collapses to (numerically)
      // zero, silently discarding the reseed (a real bug this fixes, not
      // just a test artifact: EVERY walkthrough exit hit it).
      // Not while a flight is engaged (review finding): Fly disabled the
      // controls and `flyEnd` re-enables them from the tool active THEN —
      // re-enabling here would let a middle-drag orbit fight the fly writes.
      if (WALKTHROUGH_TOOL_NAMES.has(toolController.activeToolName) && !(flyHold || flyLatched)) {
        controls.enabled = true
        camera.getWorldDirection(walkthroughForwardV)
        // The RAW distance under perspective. `effectiveDistance` normalizes
        // by the fov so screen-constant sizing (grid LOD, guide dashes) reads
        // the same under either projection — a different quantity from the
        // eye→pivot distance being reseeded here, and applying it put the
        // pivot up to 4× too far after a wide-fov Look Around.
        const dist = rig.projection === 'perspective'
          ? controls.getDistance()
          : rig.effectiveDistance(controls.getDistance())
        controls.target.copy(camera.position).addScaledVector(walkthroughForwardV, dist)
        // `update` pulls an eye farther than the limits back in.
        admitViewDistance(dist)
        stopInertia(controls)
        controls.update()
      }
      // ONE unconditional assignment covering every case below, including
      // ones (Rectangle, Move, Position Camera, …) that never mention
      // `activeCameraTool` themselves — see `activeCameraToolForName`'s doc
      // (finding C, camera-fov-fixes): previously this was assigned only
      // inside the Orbit/Pan/Zoom/Zoom Window/default cases, so a switch
      // straight from Zoom to a NAMED tool fell through that tool's own
      // case without ever clearing it, leaving the FOV readout stuck
      // showing the stale Zoom reading.
      activeCameraTool = activeCameraToolForName(toolName)
      // A mid-hold Ctrl/Meta tap must not survive a tool switch: without
      // this, holding Ctrl on Scale then clicking over to Push/Pull before
      // releasing would leave a tap armed against the OLD tool, and the
      // eventual keyup would resolve against whichever tool is active by
      // then. `CleanModifierTap` also records the tool instance each tap
      // armed against and re-checks it at keyup — this reset is the first
      // line of defense for switches that go through switchToolRef; the
      // instance check covers switches that don't (e.g. beginDragMove's
      // direct toolController.setTool).
      ctrlTap.reset()
      modeModifierTap.reset()
      multiClick.reset()
      // A Smooth object shows its cage whenever a tool other than Select is active.
      sceneRenderer.setCageOverlay(toolName !== 'Select')
      // The outgoing tool (if registered) releases what it holds.
      disposeActiveRegisteredTool()
      switch (toolName) {
        case 'Paint': {
          cameraModeRef.current = false
          controls.mouseButtons.LEFT = null
          const pt = makePaintTool()
          pt.setCurrentMaterial(currentMaterialIdRef.current)
          toolController.setTool(pt)
          break
        }
        case 'Position Texture':
          cameraModeRef.current = false
          controls.mouseButtons.LEFT = null
          toolController.setTool(makePositionTextureTool())
          break
        case 'Move':
          cameraModeRef.current = false
          controls.mouseButtons.LEFT = null
          toolController.setTool(makeMoveTool())
          break
        case 'Rotate':
          cameraModeRef.current = false
          controls.mouseButtons.LEFT = null
          toolController.setTool(makeRotateTool())
          break
        case 'Scale':
          cameraModeRef.current = false
          controls.mouseButtons.LEFT = null
          toolController.setTool(makeScaleTool())
          break
        case 'Flip':
          cameraModeRef.current = false
          controls.mouseButtons.LEFT = null
          toolController.setTool(makeFlipTool())
          break
        case 'Tape Measure':
          cameraModeRef.current = false
          controls.mouseButtons.LEFT = null
          toolController.setTool(makeTapeMeasureTool())
          break
        case 'Dimension':
          cameraModeRef.current = false
          controls.mouseButtons.LEFT = null
          toolController.setTool(makeDimensionTool())
          break
        case 'Text':
          cameraModeRef.current = false
          controls.mouseButtons.LEFT = null
          toolController.setTool(makeTextTool())
          break
        case 'Protractor':
          cameraModeRef.current = false
          controls.mouseButtons.LEFT = null
          toolController.setTool(makeProtractorTool())
          break
        case 'Slice':
          cameraModeRef.current = false
          controls.mouseButtons.LEFT = null
          toolController.setTool(makeSliceTool())
          break
        case 'Section Plane':
          cameraModeRef.current = false
          controls.mouseButtons.LEFT = null
          toolController.setTool(makeSectionPlaneTool())
          break
        case 'Edit Vertex':
          cameraModeRef.current = false
          controls.mouseButtons.LEFT = null
          toolController.setTool(makeEditVertexTool())
          break
        case 'Drawing Axes':
          cameraModeRef.current = false
          controls.mouseButtons.LEFT = null
          toolController.setTool(makeAxesTool())
          break
        case 'Position Camera':
          cameraModeRef.current = false
          controls.mouseButtons.LEFT = null
          controls.enabled = false
          toolController.setTool(makePositionCameraTool())
          break
        case 'Look Around':
          cameraModeRef.current = false
          controls.mouseButtons.LEFT = null
          controls.enabled = false
          toolController.setTool(makeLookAroundTool())
          break
        case 'Walk':
          cameraModeRef.current = false
          controls.mouseButtons.LEFT = null
          controls.enabled = false
          toolController.setTool(makeWalkTool())
          break
        case 'Orbit':
          cameraModeRef.current = true
          controls.mouseButtons.LEFT = THREE.MOUSE.ROTATE
          toolController.resetToSelect()
          break
        case 'Pan':
          cameraModeRef.current = true
          controls.mouseButtons.LEFT = THREE.MOUSE.PAN
          toolController.resetToSelect()
          break
        case 'Zoom':
          cameraModeRef.current = true
          controls.mouseButtons.LEFT = THREE.MOUSE.DOLLY
          toolController.resetToSelect()
          break
        case 'Zoom Window':
          // NOT cameraModeRef — this mode owns left-drag itself (a one-shot
          // rectangle, see the Zoom Window section above), not OrbitControls'
          // native orbit/pan/dolly, so geometry routing's camera-nav
          // early-return must NOT swallow it.
          cameraModeRef.current = false
          zoomWindowActive = true
          controls.mouseButtons.LEFT = null
          toolController.resetToSelect()
          break
        default:
          cameraModeRef.current = false
          controls.mouseButtons.LEFT = null
          // Registered tools (tools/registrations/) are built from the table.
          if (!activateRegisteredTool(toolName)) toolController.resetToSelect()
      }
      // Reflect the REQUESTED tool name immediately so the status bar doesn't
      // lag until the next pointer-move. Camera tools (Orbit/Pan/Zoom) call
      // resetToSelect() internally, so toolController.activeToolName would
      // read "Select" here — use the requested toolName instead. The snap
      // kind is reset to null since switching tools invalidates any prior snap.
      onStatusChangeRef.current?.(toolName, null)
      // Report the REAL active tool to the parent — same requested-name
      // reasoning as onStatusChange just above applies here too. This is
      // switchToolRef's single entry point, so every invocation reaches
      // here regardless of why it fired: an explicit prop-driven switch, an
      // auto-handoff (Position Camera → Look Around), an Escape-to-Select,
      // or a one-shot revert — making `activeTool` (App.tsx state) truthful
      // for all of them instead of only the explicit ones.
      onInternalToolChangeRef.current?.(toolName)
      onInferenceChangeRef.current?.(null)
      // Show (or hide) the persistent FOV readout for the tool just entered
      // — AFTER activeCameraTool above has settled on its new value (design
      // §2 / finding 4b: entering Zoom in perspective must show the current
      // fov immediately, not wait for the first typed digit).
      refreshFovReadout()
      // Tool-aware cursor: derived from the same Material Symbols
      // icon as the toolbar button, so the active tool is readable from the
      // pointer. The canvas owns its cursor — the only writers besides this
      // switch are the shift-pan swap and MoveTool's copy-toggle badge
      // (makeMoveTool), both routed through the same cursorFor pipeline.
      lastToolCursorName = toolName
      renderer.domElement.style.cursor = cursorFor(toolName)
      syncWaitCursor()
      // The outgoing tool's drawing-plane cue (if any) no longer applies —
      // don't wait for the next pointer move to hide it (design §6 bullet 1).
      drawPlaneCueLayer.clear()
      faceCueLayer.clear()
      scheduleRender()
    }

    // ------------------------------------------------------------------ OrbitControls
    // middle-drag = orbit, Shift+middle-drag = pan, wheel = dolly-to-cursor;
    // right-drag is Fly's, outside OrbitControls (RIGHT: null). Extracted
    // (docs/design/camera.md §1) so `rebindControlsForProjectionChange` below
    // can dispose and recreate an OrbitControls bound to whichever camera
    // just became active — OrbitControls binds to one camera for its whole
    // lifetime, so a projection change can't just mutate `.object`.
    // Precise orbit (docs/design/camera.md §7): Ctrl (Windows/Linux) / ⌘
    // (macOS) HELD turns the camera's inertia off — damping disabled, so a
    // drag tracks the pointer 1:1 and stops dead on release — for as long as
    // the key is down. Tracked here so `configureControls` re-applies it to
    // a rebuilt controls instance (a projection toggle mid-hold must not
    // silently bring the inertia back). Shift is taken (pan) and Option is
    // a window-manager drag on some Linux desktops; Ctrl/⌘ was the one free
    // modifier that works everywhere (on macOS the OS turns a Ctrl+left
    // press into a secondary click before the page sees it, so ⌘ is the one
    // to hold there — the guide says so) — OrbitControls' own reading of it
    // (invert the button) is overridden at press by `onOrbitPressForceBase`
    // below.
    let preciseOrbitHeld = false
    // The base binding (orbit or pan) of the mouse button currently held
    // down for a camera drag, or null when no switchable drag is live. Set
    // in `onCameraPointerDown` (a window CAPTURE listener, so it is current
    // before OrbitControls sees the press) and read by the Shift handlers
    // to invert the drag in flight — see orbitDragSwitch.ts.
    let activeDragBase: SwitchableDrag | null = null
    // The last pointer position seen over the canvas, in client pixels —
    // the origin a mid-drag switch re-seeds its gesture at.
    const lastPointerClient = { x: 0, y: 0 }
    // Whether the pointer is within the canvas's bounds: set by its moves and
    // enter, cleared when it leaves them (an overlay coming up over a resting
    // pointer also fires a leave, at the same point, and does not clear it).
    // `lastPointerClient` and the held ray outlive the pointer's leaving, so
    // the held-pointer replay asks this.
    let pointerInsideCanvas = false
    // Where the pointer last rested for that replay: its last move over the
    // canvas, or the point it left the canvas at (a dock or panel inside the
    // canvas's bounds then shows there instead of the canvas). Kept apart
    // from `lastPointerClient`, the mid-drag switch's origin.
    const pointerRestClient = { x: 0, y: 0 }
    // The buttons held as of the last pointer event on the canvas
    // (`PointerEvent.buttons`): a press owns the pointer, so the transform
    // tools' hover highlight stays off until every button is up.
    let heldButtons = 0
    function configureControls(c: OrbitControls): void {
      // The right button is Fly's unless the right-drag pan setting is on
      // (`rightPans` says when a press actually pans). Projection changes
      // rebuild the controls through this function.
      c.mouseButtons = {
        LEFT: null,
        MIDDLE: THREE.MOUSE.ROTATE,
        RIGHT: getRightButtonPan() ? THREE.MOUSE.PAN : null,
      }
      // OrbitControls reads `camera.up` once, at construction; every update
      // must follow it or a rebuild while `up` is not +Z (a plan scene)
      // turns orbits about the wrong axis for good (orbitAxis.ts).
      followCameraUp(c)
      c.zoomToCursor = true
      c.enableDamping = inertiaEnabled(preciseOrbitHeld, getSmoothCamera())
      c.zoomSpeed = getZoomWheelSpeed()
      c.dampingFactor = 0.08
      c.screenSpacePanning = true
      // From the world-length state, never re-hardcoded: a controls rebuild
      // (projection toggle, `setCamera`, a parallel Scene restore) used to
      // reset these to the mount constants and silently discard whatever
      // Zoom Extents/rescale had derived.
      c.minDistance = worldLimits.minDistance
      c.maxDistance = worldLimits.maxDistance
      c.enablePan = true
      // The eye must never rest at the ±Z poles. Exactly at a pole the view
      // basis is gimbal-degenerate (look ∥ up), and even NEAR one it is
      // ill-conditioned: with world-up +Z, screen roll tracks the azimuth of
      // the camera's tiny lateral offset, so at a polar angle of ~1e-6 rad
      // (OrbitControls' own makeSafe floor) sub-µm position jitter re-rolls
      // the whole frame on every damping-tail repaint — severe whole-viewport
      // shimmer. The Top/Bottom standard views already embody the safe margin
      // (their baked eyes sit POLE_TILT off the pole — see STANDARD_VIEWS);
      // hold free orbit to the polar angle of that very pose, atan(POLE_TILT),
      // so the two margins share one constant and cannot drift apart (and so
      // controls.update() leaves the Top/Bottom framing itself untouched).
      // ≈0.057° — imperceptible. An orbit that would enter the margin hops
      // across the pole instead (orbitAxis.ts).
      c.minPolarAngle = Math.atan(POLE_TILT)
      c.maxPolarAngle = Math.PI - Math.atan(POLE_TILT)
      // Ortho zoom clamp (docs/design/camera.md §1): OrbitControls treats
      // wheel-zoom under an OrthographicCamera as scaling `.zoom` instead of
      // dollying distance, and defaults to NO clamp at all (`minZoom: 0`,
      // `maxZoom: Infinity`) — zooming out under parallel projection could
      // drive `zoom` toward 0, sending `CameraRig.effectiveDistance` toward
      // Infinity and silently rendering guide dashes solid. Mirror the same
      // reachable visual range `minDistance`/`maxDistance` give perspective
      // (see `orthoZoomBounds`'s doc for the derivation).
      const { minZoom, maxZoom } = orthoZoomBounds(c.minDistance, c.maxDistance)
      c.minZoom = minZoom
      c.maxZoom = maxZoom
    }
    // `let`, not `const`: `rebindControlsForProjectionChange` disposes and
    // replaces this with a new instance bound to the newly-active camera
    // (OrbitControls supports OrthographicCamera natively — dolly becomes
    // zoom, zoomToCursor works for both — docs/design/camera.md §1).
    let controls = new OrbitControls(camera, renderer.domElement)
    configureControls(controls)
    // Settings ▸ View, applied live: wheel speed, orbit inertia, and the
    // tool pointer follow the setting without a reload.
    const unsubscribeZoomWheelSpeed = subscribeZoomWheelStop(() => { controls.zoomSpeed = getZoomWheelSpeed() })
    const unsubscribeSmoothCamera = subscribeSmoothCamera(() => {
      // Turned off mid-coast, the tail still pending would otherwise be
      // applied in one step.
      if (!getSmoothCamera()) stopInertia(controls)
      controls.enableDamping = inertiaEnabled(preciseOrbitHeld, getSmoothCamera())
    })
    const unsubscribeRightButtonPan = subscribeRightButtonPan((pan) => {
      controls.mouseButtons.RIGHT = pan ? THREE.MOUSE.PAN : null
    })
    const unsubscribeToolPointer = subscribeShowToolPointer(() => {
      // A live Shift-pan / Shift-fov / fov drag / eyedropper cursor wins; its
      // own restore reads the setting when the gesture ends.
      if (!mayReapplyToolCursor({
        shiftPan: shiftPanActive,
        shiftFov: shiftFovCursorActive,
        fovDrag: fovDragState !== null,
        eyedropper: paintEyedropperActive,
      })) return
      renderer.domElement.style.cursor = cursorFor(lastToolCursorName)
    })

    // Camera-drag notifications: tell the parent while a pointer-drag
    // navigation is in flight so it can fade the contextual dock out of the
    // way. OrbitControls' 'start'/'end' also fire as an immediate pair on
    // every wheel tick, so gate 'start' on a pointer actually being down —
    // the window-level CAPTURE listeners below run before OrbitControls' own
    // element-level pointerdown handler (which dispatches 'start' from inside
    // the same event), so the flag is always current by then.
    let cameraPointerDown = false
    let cameraDragActive = false
    // Drag OWNERSHIP mirrors OrbitControls' own: the FIRST button down owns
    // the gesture until every button is up. A second button chorded onto a
    // live drag is ignored by OrbitControls (`_isTrackingPointer` — same
    // pointerId), so it must not overwrite `activeDragBase` either, or a
    // later Shift tap would "restore" the wrong base and flip a still-live
    // orbit into a pan with no modifier held (adversarial review finding).
    // `ev.buttons` on a pointerup is the set STILL held after this release.
    // A model viewer (the Library's 3D view) sits in this window, and these
    // listeners are the window's: each one that would act on a press or a key
    // leaves an event from inside a viewer alone (design model-viewer D34).
    // Releases that only clear held state still pass.
    function onCameraPointerDown(ev: PointerEvent): void {
      if (isViewerEvent(ev)) return
      // A press takes the camera from a scroll still running.
      scrollGesture.finish()
      if (cameraPointerDown) return
      cameraPointerDown = true
      activeDragBase = baseBindingFor(ev.button, controls.mouseButtons.LEFT, rightPans())
    }
    function onCameraPointerUp(ev: PointerEvent): void {
      if (ev.type === 'pointerup' && ev.pointerType === 'mouse' && ev.buttons !== 0) return
      cameraPointerDown = false
      activeDragBase = null
    }
    function levelOrbitAxisOnStart(): void {
      // A wheel tick also dispatches 'start'/'end' but no pointer is down:
      // zooming must not touch the camera's pose or up. The view die drives
      // its own drag (`dieOrbiting`).
      if (!cameraPointerDown && !dieOrbiting) return
      levelOrbitAxis(controls, POLE_TILT)
    }
    function onControlsStart(): void {
      if (!cameraPointerDown || cameraDragActive) return
      cameraDragActive = true
      onCameraDragChangeRef.current?.(true)
    }
    function onControlsEnd(): void {
      if (!cameraDragActive) return
      cameraDragActive = false
      onCameraDragChangeRef.current?.(false)
    }
    window.addEventListener('pointerdown', onCameraPointerDown, true)
    window.addEventListener('pointerup', onCameraPointerUp, true)
    window.addEventListener('pointercancel', onCameraPointerUp, true)
    // Bundles every listener a live `controls` instance needs — called once
    // at creation above (via the initial call below) and again after
    // `rebindControlsForProjectionChange` recreates the instance. `scheduleRender`/
    // `recordCameraInput` are declared later in this effect but, like
    // `apertureBasis` above, this is a `function` declaration (hoisted) only
    // ever CALLED after both exist.
    // Ctrl/⌘ at press means PRECISE orbit/pan, not OrbitControls' built-in
    // "invert the button" — undone right after its own pointerdown handler
    // ran. A bubble-phase listener on the SAME element, registered right
    // after the controls instance connects its own (inside
    // `attachControlsListeners`, so a rebuilt instance keeps the order), is
    // what guarantees it runs after OrbitControls' for the same press. The
    // clean-tap trackers are reset too: holding the modifier through a drag
    // is not a tap, and releasing it afterwards must not flip Scale's anchor
    // or Push/Pull's extrude-as-new mode as a side effect.
    function onOrbitPressForceBase(ev: PointerEvent): void {
      if (!(ev.ctrlKey || ev.metaKey) || ev.shiftKey) return
      if (baseBindingFor(ev.button, controls.mouseButtons.LEFT, rightPans()) === null) return
      forceBaseAfterPress(controls, ev, controls.mouseButtons.LEFT, rightPans())
      ctrlTap.reset()
      modeModifierTap.reset()
    }
    function attachControlsListeners(c: OrbitControls): void {
      renderer.domElement.removeEventListener('pointerdown', onOrbitPressForceBase)
      renderer.domElement.addEventListener('pointerdown', onOrbitPressForceBase)
      // First, so the gesture that follows turns about world ±Z whatever
      // `up` a scene, the API or a tween left on the camera.
      c.addEventListener('start', levelOrbitAxisOnStart)
      c.addEventListener('start', onControlsStart)
      c.addEventListener('start', cancelCameraTween)
      c.addEventListener('end', onControlsEnd)
      c.addEventListener('change', scheduleRender)
      c.addEventListener('change', recordCameraInput)
      c.addEventListener('change', noteCameraMoved)
      // The tool preview follows a middle-button orbit (fly-navigation.md
      // §3.6) — see `reresolveToolDuringCameraDrag` in the Fly block.
      c.addEventListener('change', reresolveToolDuringCameraDrag)
    }
    attachControlsListeners(controls)

    // ------------------------------------------------------------------ clip planes + orbit pivot (cameraDepth.ts)
    /**
     * Re-derive the active camera's clip planes from the world-length
     * state: perspective follows the eye→target distance
     * (`dynamicClipPlanes`), parallel keeps the static world planes (its
     * eye never dollies, only its frustum scales). A no-op when nothing
     * changed, so it is safe per frame.
     */
    function applyClipPlanes(): void {
      const { near, far } = rig.projection === 'perspective'
        ? dynamicClipPlanes(controls.getDistance(), worldLimits)
        : { near: worldLimits.near, far: worldLimits.far }
      if (camera.near === near && camera.far === far) return
      camera.near = near
      camera.far = far
      camera.updateProjectionMatrix()
    }

    /**
     * The depth along `ray` of what the cursor is over — a solid face
     * first, else a sketch region (`pick_face_geometry` /
     * `pick_sketch_region_geometry`, both blind to the render mode), else
     * the ground plane when its hit is not absurdly far compared to the
     * current target distance (`groundHitIsUsable`). `null` means "leave
     * the pivot where it is": a grazing ray meeting z = 0 hundreds of
     * metres away is exactly the off-screen pole the fix removes.
     */
    function pickDepthAlongRay(ray: Ray): number | null {
      // Geometry, not input: the pivot is a camera question, so it lands on
      // the model in Wireframe too, where faces are no editing targets
      // (`pick_face_geometry` ignores the render mode's face policy).
      const face = wasmScene.pick_face_geometry(
        ray.origin[0], ray.origin[1], ray.origin[2],
        ray.direction[0], ray.direction[1], ray.direction[2],
      )
      if (face !== undefined) {
        try {
          return face.depth()
        } finally {
          face.free()
        }
      }
      const region = wasmScene.pick_sketch_region_geometry(
        ray.origin[0], ray.origin[1], ray.origin[2],
        ray.direction[0], ray.direction[1], ray.direction[2],
      )
      if (region !== undefined) {
        try {
          return region.depth()
        } finally {
          region.free()
        }
      }
      const ground = intersectGroundPlane(ray)
      if (ground !== null) {
        const depth = Math.hypot(ground.x - ray.origin[0], ground.y - ray.origin[1], ground.z - ray.origin[2])
        if (groundHitIsUsable(depth, controls.getDistance())) return depth
      }
      return null
    }

    /**
     * Move `controls.target` along the CURRENT view axis to the depth of
     * whatever is under the cursor, leaving the eye and the view direction
     * untouched (nothing on screen moves). Run before a wheel dolly and
     * before a middle-button orbit begins: the dolly radius becomes the
     * real distance to the surface (so zoom converges on it instead of on a
     * floor) and the orbit pivots at that surface's depth — "orbit around
     * what I'm pointing at". See cameraDepth.ts for the full rationale.
     */
    function retargetToCursorDepth(clientX: number, clientY: number): void {
      if (!controls.enabled) return
      const r = renderer.domElement.getBoundingClientRect()
      if (r.width <= 0 || r.height <= 0) return
      const ndcX = ((clientX - r.left) / r.width) * 2 - 1
      const ndcY = -((clientY - r.top) / r.height) * 2 + 1
      const ray = makeWorldRay(ndcX, ndcY, camera)
      const depth = pickDepthAlongRay(ray)
      if (depth === null) return
      const hit: [number, number, number] = [
        ray.origin[0] + ray.direction[0] * depth,
        ray.origin[1] + ray.direction[1] * depth,
        ray.origin[2] + ray.direction[2] * depth,
      ]
      const viewDir = camera.getWorldDirection(new THREE.Vector3())
      const target = targetAtDepth(
        [camera.position.x, camera.position.y, camera.position.z],
        [viewDir.x, viewDir.y, viewDir.z],
        hit,
        controls.minDistance,
      )
      if (target === null) return
      controls.target.set(target[0], target[1], target[2])
      // A surface beyond the dolly limit: widen the limit, or the next
      // update drags the eye toward the new pivot.
      admitViewDistance(controls.getDistance())
    }
    function onRetargetWheelCapture(ev: WheelEvent): void {
      // Shift+wheel is the fov gesture (onFovWheelCapture), not a dolly.
      if (ev.shiftKey) return
      retargetToCursorDepth(ev.clientX, ev.clientY)
    }
    // ---- Trackpad navigation (Settings ▸ View) ----
    // A scroll orbits and Shift plus scroll pans, through the controls' own
    // rotate and pan calls, so a pole is crossed as by a drag. Damping is off
    // for the gesture: the operating system already supplies momentum.
    const scrollGesture = createScrollGesture({
      retarget: retargetToCursorDepth,
      begin: () => {
        stopInertia(controls)
        beginOrbitDrag()
      },
      end: () => {
        stopInertia(controls)
        controls.enableDamping = inertiaEnabled(preciseOrbitHeld, getSmoothCamera())
        endOrbitDrag()
      },
    })
    /** Registered after Fly's and the field-of-view wheel listeners, which
     * keep their events, and before the retarget one. Whatever is not taken
     * here ends a running scroll and goes on to zoom as always. */
    function onScrollNavigationWheelCapture(ev: WheelEvent): void {
      if (ev.target !== renderer.domElement) return
      const action = getTrackpadNavigation() ? scrollAction(ev) : null
      // `cameraPointerDown` covers a pointer drag and a die drag.
      if (action === null || !controls.enabled || cameraPointerDown || flyEngaged()) {
        scrollGesture.finish()
        return
      }
      ev.preventDefault()
      ev.stopImmediatePropagation()
      scrollGesture.feed(ev.clientX, ev.clientY)
      // Per event: a setting change, a modifier release or a projection
      // toggle mid-scroll puts damping back.
      controls.enableDamping = false
      if (action.mode === 'orbit') rotateByDrag(action.dx, action.dy)
      else controls.pan(action.dx, action.dy)
      scheduleRender()
      // The tool's preview follows the camera, as under a drag; a pending
      // operation is left as it is.
      if (!leavesSnapToSettle()) reresolveToolAtPointer()
    }
    function onRetargetPointerDownCapture(ev: PointerEvent): void {
      // Middle orbits, optional right-drag pans, and the left button drives
      // OrbitControls while a camera tool is active. A pan
      // moves by the eye-to-target distance per pixel, so it too needs the
      // target at the depth under the cursor: a camera whose target sits a
      // hand's width from the eye (a SketchUp scene placed with Look Around)
      // would otherwise barely pan.
      // (Zoom Window draws its own rectangle and scales from the distance it
      // finds afterwards; OrbitControls does not drive that press.)
      const drivesControls =
        ev.button === 1 || (ev.button === 2 && rightPans()) ||
        (ev.button === 0 && activeCameraTool !== null && activeCameraTool !== 'ZoomWindow')
      if (!drivesControls) return
      retargetToCursorDepth(ev.clientX, ev.clientY)
    }

    // Prevent the browser context menu on the canvas: the right button is a
    // camera button (a pan, or Fly's hold-to-fly engagement,
    // docs/design/fly-navigation.md §3.1), and a menu popping on the press or
    // release would interrupt either.
    function onContextMenu(ev: MouseEvent): void {
      ev.preventDefault()
    }
    renderer.domElement.addEventListener('contextmenu', onContextMenu)

    /**
     * Rebind OrbitControls to whichever camera is now `rig.active`, right
     * after a `rig.toggleProjection()` call — extracted so the interactive
     * Camera ▸ Parallel Projection toggle (`toggleProjection` below) and the
     * test-pinning `setCamera` helper (which force-toggles to perspective)
     * share the SAME dispose/recreate/configure/attach dance rather than one
     * of them reimplementing half of it inline. `setCamera` used to do
     * exactly that — force `rig.toggleProjection` but leave `controls` bound
     * to the now-inactive camera, permanently freezing input, since
     * OrbitControls binds to one camera for its whole lifetime and a
     * projection change can't just mutate `.object`.
     *
     * Also clears any in-flight typed FOV entry (`cancelFovEntry` —
     * Escape-like discard, not commit; matches the VCB idiom, camera.md
     * §2): a value typed under perspective and left uncommitted across a
     * toggle would otherwise silently apply the STALE typed number once the
     * round trip lands back on perspective.
     *
     * `refreshFovReadout` runs UNCONDITIONALLY after that, regardless of
     * whether a buffer was typing (finding D, camera-fov-fixes):
     * `cancelFovEntry` early-returns — by design — when nothing was typed,
     * so it alone never refreshes the readout's TEXT, only its typed-entry
     * state. But the readout's text depends on `rig.projection` too (parallel
     * has no fov to show), and that just changed, so a toggle with no
     * in-flight typing left the readout showing whatever it said under the
     * PREVIOUS projection until some unrelated later event happened to
     * refresh it.
     */
    function rebindControlsForProjectionChange(): void {
      // Defensive: abort any in-flight Shift-fov drag BEFORE reading
      // `prevLeft` below, so a (practically unreachable — see
      // onFovDragPointerDownCapture's perspective-only gate) mid-drag
      // projection change doesn't carry a leaked `mouseButtons.LEFT ===
      // null` onto the freshly rebuilt `controls`.
      abortFovDrag()
      const prevLeft = controls.mouseButtons.LEFT
      const prevTarget = controls.target.clone()
      // Preserve `.enabled` across the rebuild — a fresh OrbitControls
      // defaults to enabled, which would silently re-enable orbiting if a
      // Parallel Projection toggle (independent of the active tool) fires
      // WHILE a walkthrough tool (Position Camera/Look Around/Walk,
      // camera.md §4) has it deliberately disabled.
      const prevEnabled = controls.enabled
      camera = rig.active
      controls.dispose()
      controls = new OrbitControls(camera, renderer.domElement)
      configureControls(controls)
      controls.mouseButtons.LEFT = prevLeft
      controls.target.copy(prevTarget)
      controls.enabled = prevEnabled
      // A zoomed-out parallel frame puts the perspective eye far back.
      if (rig.projection === 'perspective') admitViewDistance(camera.position.distanceTo(prevTarget))
      controls.update()
      attachControlsListeners(controls)
      cancelFovEntry()
      refreshFovReadout()
      onProjectionChangeRef.current?.(rig.projection)
    }

    /**
     * Camera ▸ Parallel Projection (checkbox) — toggles between perspective
     * and parallel projection, visually stable at the orbit target
     * (docs/design/camera.md §1: `CameraRig.toggleProjection`).
     */
    function toggleProjection(): void {
      if (viewTurn !== null) cancelCameraTween()
      rig.toggleProjection(controls.target)
      rebindControlsForProjectionChange()
      scheduleRender()
    }
    // Push the initial projection once, mount-time — the parent's checkbox
    // otherwise has no way to learn the starting state without assuming it
    // matches CameraRig's default.
    onProjectionChangeRef.current?.(rig.projection)

    /** Direct fov setter (design §2): typing into the Zoom tool's VCB (see
     * `commitFovEntry` above) is the normal interactive path; this is the
     * equivalent direct/test entry point ViewportApi exposes alongside it. */
    function setFov(deg: number): void {
      rig.setFov(deg)
      controls.update()
      refreshFovReadout()
      scheduleRender()
    }

    // Shift-in-Orbit -> temporary Pan. OrbitControls handles the PRESS
    // natively: with mouseButtons.LEFT === MOUSE.ROTATE, holding Shift
    // during onMouseDown makes it pan instead of rotate (see
    // OrbitControls.js). So we must NOT touch controls.mouseButtons.LEFT here
    // — doing so would fight that built-in inversion. What OrbitControls
    // does NOT do is re-read Shift once a drag is live: pressing it halfway
    // through an orbit used to swap only the cursor while the camera kept
    // orbiting. `switchLiveDragForShift` closes that gap — a Shift keydown
    // during a live orbit turns it into a pan from the pointer's current
    // position (and kills the orbit's inertia so it stops at once), a Shift
    // keyup during a live Shift-pan turns it back — exactly as if Shift had
    // been in that state at the press. Button-agnostic: middle-drag orbits
    // and the Pan tool's left-drag invert the same way (orbitDragSwitch.ts).
    // The cursor swap below stays Orbit-tool-only, guarded by shiftPanActive
    // so keydown autorepeat doesn't re-apply the same state repeatedly, and
    // so keyup only restores the Orbit cursor if we're the ones who changed it.
    //
    // Shift-in-Zoom (camera-playtest2.md §3) is handled in the SAME pair of
    // handlers (per that design's explicit direction — extend rather than
    // add a second Shift listener), independently guarded by
    // `shiftFovCursorActive` so neither swap's autorepeat/restore logic
    // interferes with the other's. Unlike Shift-in-Orbit, this DOES have a
    // real functional effect on a drag — but that decision is made once, at
    // pointerdown, by `onFovDragPointerDownCapture`; these handlers are
    // cursor-only, exactly like the Orbit/Pan swap above.
    function switchLiveDragForShift(shiftHeld: boolean): void {
      if (activeDragBase === null) return
      const live = orbitDragState(controls)
      if (live !== 'rotate' && live !== 'pan') return
      const want = desiredDragState(activeDragBase, shiftHeld)
      if (live === want) return
      if (switchDragTo(controls, want, lastPointerClient.x, lastPointerClient.y)) scheduleRender()
    }
    function onShiftKeyDown(ev: KeyboardEvent): void {
      if (isViewerEvent(ev) || settingsPageOpen()) return
      if (ev.key !== 'Shift') return
      switchLiveDragForShift(true)
      // Move's Shift-held axis lock, and the draw tools' idle plane pin
      // (planePin.ts). Idempotent under keydown autorepeat.
      const at = toolController.activeTool
      if ('setShiftHeld' in at && !busyDropsToolInput()) {
        (at as { setShiftHeld(held: boolean): void }).setShiftHeld(true)
        // A pin changes the status hint and the plane cue without any
        // pointer movement to re-poll them. A tool that follows the view
        // gets the hover replayed at the held pointer (which refreshes
        // both), so a pin released with the cursor still gets inference's
        // patch and hint back at once; any other tool (Move, Tape Measure)
        // just has both re-polled.
        if (followsViewPlane(at)) {
          reResolveAtHeldPointer()
        } else {
          reportToolHint()
          updatePointerCues(at)
          scheduleRender()
        }
      }
      if (!shiftPanActive && activeToolPropRef.current === 'Orbit') {
        shiftPanActive = true
        // oxlint-disable-next-line lingui/no-unlocalized-strings -- tool names are identifiers
        renderer.domElement.style.cursor = cursorFor('Pan')
      }
      // `!cameraDragActive` (finding 3, camera-playtest2 review): the
      // fov-vs-dolly mode is fixed at the Zoom tool's own pointerdown and
      // never re-evaluated mid-gesture (fovDrag.ts's module doc — the same
      // "MODE FIXED AT PRESS" rule this cursor swap must respect). Once
      // OrbitControls has already started a plain dolly (`cameraDragActive`
      // is the same "a real drag is live" flag `onControlsStart`/`onControlsEnd`
      // maintain from OrbitControls' own 'start'/'end' events — it stays
      // false throughout an armed fov drag, since that drag pre-empts
      // OrbitControls entirely and it never dispatches 'start'), swapping the
      // cursor to the fov one here would claim a mode change that will not
      // happen: the drag stays a dolly no matter how long Shift is held.
      if (
        !shiftFovCursorActive &&
        !cameraDragActive &&
        activeCameraTool === 'Zoom' &&
        rig.projection === 'perspective'
      ) {
        shiftFovCursorActive = true
        // oxlint-disable-next-line lingui/no-unlocalized-strings -- tool names are identifiers
        renderer.domElement.style.cursor = cursorFor('Zoom Window')
      }
    }
    function onShiftKeyUp(ev: KeyboardEvent): void {
      if (ev.key === 'Shift') {
        switchLiveDragForShift(false)
        const at = toolController.activeTool
        // Same `reportToolHint()` gap `onAltKeyUp` fixes for its own
        // modifier (see that handler's comment below): a plain Shift
        // release has no keydown-driven re-poll of its own, so a tool's
        // Shift-provenance status hint (e.g. TapeMeasureTool's axis-lock
        // wording, tape-measure-rework WP-7) would otherwise stay stale
        // until an unrelated event happened to re-poll it. A tool that
        // follows the view gets the full replay at the held pointer (which
        // reports the hint too).
        if ('setShiftHeld' in at) {
          (at as { setShiftHeld(held: boolean): void }).setShiftHeld(false)
        }
        if (followsViewPlane(at)) {
          reResolveAtHeldPointer()
        } else {
          reportToolHint()
        }
      }
      const releasedCleanly = ev.key === 'Shift' || !ev.shiftKey
      if (shiftFovCursorActive && releasedCleanly) {
        shiftFovCursorActive = false
        // An active drag/wheel-adjust owns the cursor until its OWN
        // gesture ends (see restoreZoomDollyBinding) — don't stomp it back
        // to the plain Zoom cursor mid-drag.
        // oxlint-disable-next-line lingui/no-unlocalized-strings -- tool names are identifiers
        if (fovDragState === null) renderer.domElement.style.cursor = cursorFor('Zoom')
      }
      if (shiftPanActive && releasedCleanly) {
        shiftPanActive = false
        // oxlint-disable-next-line lingui/no-unlocalized-strings -- tool names are identifiers
        renderer.domElement.style.cursor = cursorFor('Orbit')
      }
    }
    window.addEventListener('keydown', onShiftKeyDown)
    window.addEventListener('keyup', onShiftKeyUp)
    // A modifier pressed while a plugin command holds the document never
    // reached the tool. The press is noted; the next pointer move once busy
    // has ended reads the modifier state off that event and replays it, so a
    // key the person is still holding takes effect without a re-press.
    let modifierDroppedByBusy = false
    function noteModifierDuringBusy(ev: KeyboardEvent): void {
      if (isViewerEvent(ev) || settingsPageOpen()) return
      if (ev.key !== 'Shift' && ev.key !== 'Alt' && ev.key !== 'Control' && ev.key !== 'Meta') return
      if (busyDropsToolInput()) modifierDroppedByBusy = true
    }
    window.addEventListener('keydown', noteModifierDuringBusy, true)
    function replayModifiersAfterBusy(ev: PointerEvent): void {
      if (!modifierDroppedByBusy || busyDropsToolInput()) return
      modifierDroppedByBusy = false
      const mk = (key: string): KeyboardEvent =>
        new KeyboardEvent('keydown', { key, shiftKey: ev.shiftKey, altKey: ev.altKey, ctrlKey: ev.ctrlKey, metaKey: ev.metaKey })
      /* oxlint-disable lingui/no-unlocalized-strings -- DOM key names, not copy */
      if (ev.shiftKey) onShiftKeyDown(mk('Shift'))
      if (ev.altKey) onAltKeyDown(mk('Alt'))
      if (ev.ctrlKey) onGuideSuppressKeyDown(mk('Control'))
      else if (ev.metaKey) onGuideSuppressKeyDown(mk('Meta'))
      /* oxlint-enable lingui/no-unlocalized-strings */
      if (ev.altKey && (ev.ctrlKey || ev.metaKey)) applyPrecision(true)
    }

    // Precise orbit: Ctrl/⌘ HELD = no inertia (see `preciseOrbitHeld`).
    // Keydown (not autorepeat) enters it — also stopping any coasting tail
    // in flight, the most direct "stop" there is — and the release of the
    // LAST held one of the pair leaves it (a keyup's own ctrlKey/metaKey
    // already reflect the release). Entering it during a live camera drag
    // is a hold, not a tap: reset the clean-tap trackers so the eventual
    // release doesn't flip Scale's anchor / Push/Pull's mode.
    function onPreciseModifierKeyDown(ev: KeyboardEvent): void {
      if (isViewerEvent(ev) || settingsPageOpen()) return
      if ((ev.key !== 'Control' && ev.key !== 'Meta') || ev.repeat) return
      preciseOrbitHeld = true
      setPreciseOrbit(controls, true)
      const live = orbitDragState(controls)
      if (live === 'rotate' || live === 'pan') {
        ctrlTap.reset()
        modeModifierTap.reset()
      }
      scheduleRender()
    }
    function onPreciseModifierKeyUp(ev: KeyboardEvent): void {
      if (ev.key !== 'Control' && ev.key !== 'Meta') return
      if (ev.ctrlKey || ev.metaKey) return // the other one is still held
      preciseOrbitHeld = false
      setPreciseOrbit(controls, false)
      controls.enableDamping = inertiaEnabled(false, getSmoothCamera())
    }
    // A blur swallows the keyup (Cmd-Tab is the canonical case: the ⌘ that
    // switched apps is still down when focus leaves) — same posture as
    // `onWindowBlurClearsShiftLock` just below.
    function onWindowBlurClearsPreciseOrbit(): void {
      if (!preciseOrbitHeld) return
      preciseOrbitHeld = false
      setPreciseOrbit(controls, false)
      controls.enableDamping = inertiaEnabled(false, getSmoothCamera())
    }
    window.addEventListener('keydown', onPreciseModifierKeyDown)
    window.addEventListener('keyup', onPreciseModifierKeyUp)
    window.addEventListener('blur', onWindowBlurClearsPreciseOrbit)

    // A blur (Cmd-Tab, devtools, another window) swallows the keyup that
    // would otherwise release Shift — without this, a tool's Shift-
    // provenance axis lock (e.g. TapeMeasureTool's `_shiftAxisLock`,
    // tape-measure-rework WP-7) stays stranded true after the window loses
    // focus, even though Shift is no longer physically held. Same posture
    // as `onWindowBlurClearsEyedropper`/`onWindowBlurClearsPrecision` below.
    function onWindowBlurClearsShiftLock(): void {
      const at = toolController.activeTool
      if ('setShiftHeld' in at) {
        (at as { setShiftHeld(held: boolean): void }).setShiftHeld(false)
      }
      if (followsViewPlane(at)) {
        reResolveAtHeldPointer()
      } else {
        reportToolHint()
      }
    }
    window.addEventListener('blur', onWindowBlurClearsShiftLock)

    // Ctrl toggles the active tool's durable center-anchor (Scale's
    // `toggleCenterAnchor`) and, on Windows/Linux only, Move's/Rotate's
    // durable copy toggle (`toggleCopyMode` — macOS uses Option instead, via
    // each tool's own `onKey`; see `platform.ts`'s `COPY_MODIFIER_KEY` and
    // MoveTool's module doc). Like Shift above, a BARE Control keydown
    // reports ctrlKey:true, so the generic key path in onKeyDown (gated on
    // `!isMod`) never carries it — hence a dedicated listener. Fire on a
    // CLEAN TAP only: Control pressed and released with NO other key in
    // between. Toggling on the leading keydown would also flip the anchor
    // (or the copy mode) as a side effect of every Ctrl chord (Ctrl+Z undo,
    // Ctrl+A select-all, …), which the clean-tap guard prevents.
    //
    // This listener and the Push/Pull one just below both live at window
    // scope and both watch the SAME bare Ctrl/Meta keydown, regardless of
    // which tool is active — so a tap that starts while Scale is active but
    // ends (keyup) after the user has switched to Push/Pull would otherwise
    // fire Push/Pull's toggle (and the reverse fires Scale's). `CleanModifierTap`
    // (see cleanModifierTap.ts) fixes this structurally: it records which
    // tool instance was active AT KEYDOWN and only reports a fired tap if
    // that same instance is STILL active at keyup, so a mid-hold switch
    // silently drops the tap instead of misdirecting it. `.reset()` is also
    // called on every tool switch (see switchToolRef/beginDragMove above) as
    // a belt-and-suspenders clear.
    // Click-count for pointerdown, reconstructed because Chromium reports
    // `detail === 0` on pointer events (see multiClick.ts). Reset alongside
    // `ctrlTap` on tool switches and on blur: two clicks either side of an
    // unrelated event are not a double-click however close together they land.
    const multiClick = new MultiClickTracker()
    const ctrlTap = new CleanModifierTap<Tool>((key) => key === 'Control')
    function onCtrlKeyDown(ev: KeyboardEvent): void {
      // A tap armed outside is over once a key lands in a viewer, or on the
      // Settings page.
      if (isViewerEvent(ev) || settingsPageOpen() || busyDropsToolInput()) {
        ctrlTap.reset()
        return
      }
      ctrlTap.onKeyDown(ev, toolController.activeTool)
    }
    function onCtrlKeyUp(ev: KeyboardEvent): void {
      if (isViewerEvent(ev) || settingsPageOpen() || busyDropsToolInput()) {
        ctrlTap.reset()
        return
      }
      const armedTool = ctrlTap.onKeyUp(ev, toolController.activeTool)
      if (armedTool === null) return
      if ('toggleCenterAnchor' in armedTool) {
        (armedTool as { toggleCenterAnchor(): void }).toggleCenterAnchor()
        scheduleRender()
      } else if (!isMac && 'toggleCopyMode' in armedTool) {
        // Move/Rotate on Windows/Linux: macOS keeps this on Option instead
        // (each tool's own `onKey`), so this branch is gated off there —
        // without it, a clean Control tap on macOS would ALSO flip copy
        // mode alongside a deliberate Option tap.
        (armedTool as { toggleCopyMode(): void }).toggleCopyMode()
        scheduleRender()
        reportToolHint()
      }
    }
    // Capture phase: dialogs/menus/the palette stopPropagation() Escape's
    // keydown at the bubble phase (see dialogs.test.tsx's
    // expectEscapeStopsPropagationToWindow) to keep it from ALSO firing the
    // Viewport's own Escape handling underneath them. That stopPropagation
    // runs before the event would otherwise reach this bubble-phase listener,
    // so a Ctrl-tap armed just before an Escape-dismissed dialog would never
    // see the Escape and never disarm — leaving `ctrlTapClean` true for the
    // keyup that follows, and firing `toggleCenterAnchor` as a side effect of
    // dismissing an unrelated overlay. Capture fires window → document →
    // target, strictly before any bubble-phase stopPropagation downstream, so
    // this listener sees every keydown regardless of what swallows it later.
    // Pure bookkeeping (no preventDefault, no dependency on handler order),
    // so moving it to capture changes nothing else about it.
    window.addEventListener('keydown', onCtrlKeyDown, true)
    window.addEventListener('keyup', onCtrlKeyUp)

    // Ctrl/Cmd toggles Push/Pull's durable extrude-as-new-object mode
    // (design tool-parity §2 — SketchUp's "leave original face", the
    // Move-copy idiom applied to Push/Pull). Same reasoning as the Ctrl
    // listener just above (a bare Control/Meta keydown reports
    // ctrlKey/metaKey: true on itself, so the generic `!isMod` key path
    // never carries it) — a dedicated listener, watching EITHER key so Ctrl
    // (Windows/Linux) and Cmd (macOS) both work. Fires on a CLEAN TAP of
    // either, with no other key in between, for the same chord-safety
    // reason as Scale's tap guard (Ctrl+Z / Ctrl+A / etc. must not toggle
    // it as a side effect). Also tool-scoped at keydown/keyup for the same
    // mid-hold-switch reason documented on `ctrlTap` above.
    //
    // The same tap drives the draw tools' Detached toggle (Line, Rectangle,
    // Circle, Polygon, Arc — separate-shapes design §6.2): Ctrl is unused on
    // them, and Push/Pull's tap is the precedent for accepting Control or
    // Meta on every platform.
    const modeModifierTap = new CleanModifierTap<Tool>((key) => key === 'Control' || key === 'Meta')
    function onModeModifierKeyDown(ev: KeyboardEvent): void {
      if (isViewerEvent(ev) || settingsPageOpen() || busyDropsToolInput()) {
        modeModifierTap.reset()
        return
      }
      modeModifierTap.onKeyDown(ev, toolController.activeTool)
    }
    function onModeModifierKeyUp(ev: KeyboardEvent): void {
      if (isViewerEvent(ev) || settingsPageOpen() || busyDropsToolInput()) {
        modeModifierTap.reset()
        return
      }
      const armedTool = modeModifierTap.onKeyUp(ev, toolController.activeTool)
      if (armedTool === null) return
      if ('toggleExtrudeAsNew' in armedTool) {
        (armedTool as { toggleExtrudeAsNew(): void }).toggleExtrudeAsNew()
        reportToolHint()
        // The face cue recolors at once: orange pushes the face, blue makes a new object.
        updateFaceCue(armedTool)
        scheduleRender()
      } else if ('toggleDetached' in armedTool) {
        // Alt held while Ctrl/Cmd releases is the precision-snap chord, not a tap.
        if (ev.altKey) return
        (armedTool as { toggleDetached(): void }).toggleDetached()
        reportToolHint()
        updatePointerCues(armedTool)
        scheduleRender()
      }
    }
    window.addEventListener('keydown', onModeModifierKeyDown)
    window.addEventListener('keyup', onModeModifierKeyUp)
    // Blur swallows the keyup (Cmd-Tab): drop any stale arm.
    function onWindowBlurClearsModeModifierTap(): void {
      modeModifierTap.reset()
    }
    window.addEventListener('blur', onWindowBlurClearsModeModifierTap)
    // A modifier held while the wheel turns is a chord (Ctrl plus scroll
    // zooms), not a tap of it. Window capture, ahead of every wheel listener
    // that may stop the event.
    function onWheelClearsModifierTaps(): void {
      ctrlTap.reset()
      modeModifierTap.reset()
    }
    window.addEventListener('wheel', onWheelClearsModifierTaps, { capture: true, passive: true })

    // Ctrl/Cmd HELD during a Tape Measure gesture = measure WITHOUT
    // creating a guide (SketchUp parity, tape-measure-rework WP-7 item 1) —
    // a LIVE held-state dispatch, same posture as `onShiftKeyDown`/
    // `onShiftKeyUp` above, NOT the CLEAN-TAP dispatch `onCtrlKeyDown`/
    // `onModeModifierKeyDown` use just above for Scale's/Push-Pull's own
    // Ctrl/Cmd bindings — those duck-type a DIFFERENT method
    // (`toggleCenterAnchor`/`toggleExtrudeAsNew`) that TapeMeasureTool
    // implements neither of, so a live hold here never reaches them, and
    // conversely a clean tap while TapeMeasureTool is active never reaches
    // `setGuideCreationSuppressed` (nothing here is TAP-scoped). Control and
    // Meta are treated as one logical modifier, same as
    // `onModeModifierKeyDown` just above — Ctrl (Windows/Linux) and Cmd
    // (macOS) both work, per this codebase's `metaKey || ctrlKey` convention
    // (see platform.ts).
    function onGuideSuppressKeyDown(ev: KeyboardEvent): void {
      if (isViewerEvent(ev) || settingsPageOpen() || busyDropsToolInput()) return
      if (ev.key !== 'Control' && ev.key !== 'Meta') return
      const at = toolController.activeTool
      if ('setGuideCreationSuppressed' in at) {
        (at as { setGuideCreationSuppressed(held: boolean): void }).setGuideCreationSuppressed(true)
      }
    }
    function onGuideSuppressKeyUp(ev: KeyboardEvent): void {
      if (ev.key !== 'Control' && ev.key !== 'Meta') return
      // Still logically held if the OTHER modifier key remains down (a rare
      // Ctrl+Cmd chord) — the live event's own flags are the authority.
      if (ev.ctrlKey || ev.metaKey) return
      const at = toolController.activeTool
      if ('setGuideCreationSuppressed' in at) {
        (at as { setGuideCreationSuppressed(held: boolean): void }).setGuideCreationSuppressed(false)
      }
      reportToolHint()
    }
    window.addEventListener('keydown', onGuideSuppressKeyDown)
    window.addEventListener('keyup', onGuideSuppressKeyUp)

    // Same blur-swallows-the-keyup gap as `onWindowBlurClearsShiftLock`
    // above — a Cmd-Tab mid-hold must not strand the suppression on.
    function onWindowBlurClearsGuideSuppress(): void {
      const at = toolController.activeTool
      if ('setGuideCreationSuppressed' in at) {
        (at as { setGuideCreationSuppressed(held: boolean): void }).setGuideCreationSuppressed(false)
      }
      reportToolHint()
    }
    window.addEventListener('blur', onWindowBlurClearsGuideSuppress)

    // Alt held while Paint is active = EYEDROPPER (paint-tool design §1).
    // Unlike Move's bare-Alt durable copy TOGGLE (no live "held right now"
    // signal to reuse — see the note below), the cursor needs the actual
    // live state, so this is its own dedicated keydown/keyup pair, same
    // posture as `onShiftKeyDown`/`onShiftKeyUp` above. `paintEyedropperActive`
    // (not just `ev.altKey`) gates the keyup restore so it only fires when
    // THIS handler is the one that changed the cursor.
    let paintEyedropperActive = false
    function onAltKeyDown(ev: KeyboardEvent): void {
      if (isViewerEvent(ev) || settingsPageOpen() || busyDropsToolInput()) return
      if ((ev.key === 'Control' || ev.key === 'Meta') && ev.altKey) return
      if (ev.key !== 'Alt') return
      const at = toolController.activeTool
      if (!(at instanceof PaintTool)) return
      at.setEyedropper(true)
      if (paintEyedropperActive) return
      paintEyedropperActive = true
      // oxlint-disable-next-line lingui/no-unlocalized-strings -- tool names are identifiers
      renderer.domElement.style.cursor = cursorFor('Paint', false, true)
    }
    function onAltKeyUp(ev: KeyboardEvent): void {
      if (ev.key !== 'Alt') return
      const at = toolController.activeTool
      if (at instanceof PaintTool) at.setEyedropper(false)
      if (!paintEyedropperActive) return
      paintEyedropperActive = false
      if (at instanceof PaintTool) {
        // oxlint-disable-next-line lingui/no-unlocalized-strings -- tool names are identifiers
        renderer.domElement.style.cursor = cursorFor('Paint')
      }
      // `onKeyDownTracked` (below) re-polls the status hint after every
      // 'keydown' — including THIS modifier's own down-press — but there is
      // no 'keyup' equivalent, so a plain Alt release must poll it itself.
      // Without this the cursor and click behavior both correctly stop
      // treating the next click as a sample (they read `PaintTool.eyedropper`
      // live), but the DISPLAYED status text stays stuck on "Alt-click a
      // face to sample" until some unrelated event happens to re-poll it.
      reportToolHint()
    }
    window.addEventListener('keydown', onAltKeyDown)
    window.addEventListener('keyup', onAltKeyUp)
    // Registered tools' own modifier holds (Fillet's Alt tap and Ctrl hold):
    // the active tool's registration reads the real key events.
    function onRegisteredToolKeyDown(ev: KeyboardEvent): void {
      if (isViewerEvent(ev) || settingsPageOpen() || busyDropsToolInput()) return
      const active = activeRegistration()
      active?.reg.onKeyDown?.(active.tool, ev, toolContext)
    }
    function onRegisteredToolKeyUp(ev: KeyboardEvent): void {
      const active = activeRegistration()
      // A held modifier let go in a viewer is no tap: the tool forgets the
      // hold. Other keys from a viewer are the viewer's, not the tool's.
      if (isViewerEvent(ev)) {
        if (isHeldModifierKey(ev.key)) active?.reg.onWindowBlur?.(active.tool)
        return
      }
      // Busy, or under the Settings page: the same, so a release completes
      // no tap.
      if (settingsPageOpen() || busyDropsToolInput()) {
        if (isHeldModifierKey(ev.key)) active?.reg.onWindowBlur?.(active.tool)
        return
      }
      active?.reg.onKeyUp?.(active.tool, ev, toolContext)
      // A held modifier let go can change what a click would take (the
      // Eraser's crease modifier): the hover highlight asks again. A key
      // going down re-polls it already (`onKeyDownTracked`).
      if (isHeldModifierKey(ev.key)) refreshAcquireHover()
    }
    window.addEventListener('keydown', onRegisteredToolKeyDown)
    window.addEventListener('keyup', onRegisteredToolKeyUp)

    // A blur (Cmd-Tab, devtools, another window) swallows the keyup that
    // would otherwise release Alt — without this, `paintEyedropperActive`
    // and `PaintTool.eyedropper` stay stuck true: the cursor and status line
    // keep promising "sample" while a click would actually PAINT, since
    // `pointerdown` re-reads `ev.altKey` live as the authority (paint-tool
    // design §1). Same posture as `onWindowBlurClearsPrecision` below — and
    // the same `reportToolHint()` gap `onAltKeyUp` just fixed above applies
    // here too, for the same reason.
    function onWindowBlurClearsEyedropper(): void {
      const at = toolController.activeTool
      // A blur swallows a registered tool's modifier keyup: forget the hold.
      const active = activeRegistration()
      active?.reg.onWindowBlur?.(active.tool)
      if (at instanceof PaintTool) at.setEyedropper(false)
      if (!paintEyedropperActive) return
      paintEyedropperActive = false
      if (at instanceof PaintTool) {
        // oxlint-disable-next-line lingui/no-unlocalized-strings -- tool names are identifiers
        renderer.domElement.style.cursor = cursorFor('Paint')
      }
      reportToolHint()
    }
    window.addEventListener('blur', onWindowBlurClearsEyedropper)

    // Ctrl+Alt (⌘+⌥ on macOS) held = PRECISION SNAPPING. The kernel's default
    // snap gravity makes a circle's center and quadrant points out-pull the
    // facet endpoints crowding them; holding the chord flattens every weight
    // so the nearest candidate wins again and a facet point is reachable.
    //
    // Why a CHORD and not a bare modifier: all four bare modifiers are taken,
    // and a bare Alt would be actively wrong. Shift is the axis lock across
    // Move/Rotate/Scale/Line (`onShiftKeyDown` above) plus OrbitControls' pan
    // inversion; a bare Control/Meta keydown arms Scale's center-anchor tap,
    // Move's/Rotate's copy toggle on Windows/Linux (`onCtrlKeyDown` above),
    // or, while Push/Pull is active, its extrude-as-new toggle
    // (`onModeModifierKeyDown` above); a bare Alt keydown is Move's and
    // Rotate's durable copy toggle on macOS (`MoveTool.onKey` /
    // `RotateTool.onKey`) and ArcTool's completion-mode cycle
    // (`ArcTool.onKey`), all reached through onKeyDown's unconditional
    // `if (!isMod) activeTool.onKey(ev)` fallback; and the arrow keys are
    // the draw-plane / axis locks.
    //
    // Adding Ctrl/Cmd is exactly what makes the chord safe: `isMod` is
    // `metaKey || ctrlKey`, so with it held onKeyDown never forwards the key
    // to a tool at all, and the Control keydown's own clean-tap arming is
    // disarmed by the Alt that follows it — so neither Move's copy mode nor
    // Scale's anchor is touched. (One residual: pressing Alt *before*
    // Ctrl/Cmd does land a bare Alt on the active tool first. That is the
    // tool's own existing binding firing on its own key, it is visible in the
    // tool's readout, and it is undone by tapping Alt again. Typing the chord
    // in its written order — Ctrl/Cmd first — avoids it entirely.)
    //
    // The state is derived from the modifier flags every key event carries
    // rather than tracked per key, so press/release order never matters and no
    // swallowed keyup can wedge the mode on.
    function precisionHeld(ev: KeyboardEvent): boolean {
      // Never while a text field owns the keyboard: the rename box and the
      // command palette do not stop propagation, and a chord typed in one of
      // them must not flip a viewport mode.
      const target = ev.target as HTMLElement | null
      if (
        target !== null &&
        (target.tagName === 'INPUT' || target.tagName === 'TEXTAREA' || target.isContentEditable)
      ) {
        return false
      }
      return ev.altKey && (ev.ctrlKey || ev.metaKey)
    }

    // `setPrecision` is idempotent and reports whether anything changed, so
    // keydown autorepeat costs nothing. On a real change the snap is
    // re-resolved at the LAST ray immediately: the mode has to visibly take
    // effect while the cursor is standing still, exactly like the live re-lock
    // after an axis-lock key. The re-resolve is skipped in the states where
    // the pointer path itself skips snapping and leaves `lastRayRef` stale —
    // camera navigation and an in-flight marquee/drag — so the toggle can
    // never repaint a cue at a ray the user has since moved away from.
    function applyPrecision(on: boolean): void {
      if (!snapService.setPrecision(on)) return
      onPrecisionChangeRef.current?.(on)
      reResolveAtHeldPointer()
    }
    /**
     * Re-run the snap at the pointer's last position without a pointer
     * event — after something that changes what the snap or the tool's
     * idle plane would be (precision held or released, a render-mode
     * switch, Shift, an idle key, the camera settling) — so the tool's
     * preview, the plane cue and the status hint follow at once rather than
     * on the next move. The ray is rebuilt from the pointer's NDC against
     * the camera as it is NOW (`resolveToolAtPointerNdc`): the ray held
     * from the last routed move was built for whatever camera stood then.
     */
    function reResolveAtHeldPointer(): void {
      const ndc = lastPointerNdcRef.current
      // Replay only with the pointer still over the canvas (it may have left
      // for the menu bar or a panel, leaving the held ray behind) and nothing
      // come up over the point it rests on (the palette, a dialog) — asked
      // of the layout at the stored client position, since `:hover` is only
      // refreshed by the next pointer event (`shouldReplayHeldPointer`).
      const replay = shouldReplayHeldPointer({
        hasHeldRay: lastRayRef.current !== null && ndc !== null,
        snapPathLive: !cameraModeRef.current && marqueeDrag === null && deferredTapDrag === null && dragMove === null,
        pointerInside: pointerInsideCanvas,
        elementAtPoint: pointerInsideCanvas ? document.elementFromPoint(pointerRestClient.x, pointerRestClient.y) : null,
        container: renderer.domElement,
      })
      if (ndc !== null && replay) resolveToolAtPointerNdc(ndc)
      reportToolHint()
      scheduleRender()
    }
    /**
     * The resolve both held-pointer replays share (`reResolveAtHeldPointer`,
     * `reresolveToolAtPointer`; each keeps its own gate): a fresh ray at
     * `ndc` against the current camera, cached as `lastRayRef` for the key
     * router's live re-lock, then the same snap resolve, tool move and cue
     * refresh as the pointer-move path. A fresh Ray object every time, so
     * no per-event pick memo keyed by the previous one can answer.
     */
    function resolveToolAtPointerNdc(ndc: { ndcX: number; ndcY: number }): void {
      const ray = makeWorldRay(ndc.ndcX, ndc.ndcY, camera)
      const viewportH = el.clientHeight
      const basis = apertureBasis()
      lastRayRef.current = { ray, viewportH, basis }
      const activeTool = toolController.activeTool
      // A screen-space drag tool (Look Around/Walk) resolves no snap, as
      // on the pointer-move path.
      const isRawDragTool = replaysWithoutSnap(activeTool)
      const constraint = !isRawDragTool && 'snapConstraint' in activeTool
        ? (activeTool as { snapConstraint(ray?: Ray): SnapConstraint | null }).snapConstraint(ray)
        : null
      const { snap: rawSnap } = isRawDragTool
        ? { snap: null }
        : snapService.resolve(ray, viewportH, basis, constraint?.anchor, constraint?.lockAxis, constraint?.lockDirection, constraint?.constraintPlane, constraint?.offPlanePoints, undefined, constraint?.facesOnly, toolController.activeToolName === 'Select', constraint?.seeThroughPoints, constraint?.fallbackPlane)
      // Same Select-only axis exclusion as the pointer-move path — see
      // `excludeAxisSnapForSelect`'s doc.
      const snap = withReferenceEdge(activeTool, toolController.activeToolName === 'Select' ? excludeAxisSnapForSelect(rawSnap) : rawSnap, ray, viewportH)
      activeTool.onPointerMove(snap, ray)
      const cueSnap = toolSnapForCues(snap, activeTool)
      cueLayer.update(cueSnap, readOnlyRef.current, getDrawingAxes(wasmScene))
      updatePointerCues(activeTool)
      publishSnapCues(cueSnap, activeTool)
    }
    function onPrecisionKey(ev: KeyboardEvent): void {
      const held = precisionHeld(ev)
      if (held && (isViewerEvent(ev) || settingsPageOpen() || busyDropsToolInput())) return
      applyPrecision(held)
    }
    function onWindowBlurClearsPrecision(): void {
      // A blur (Cmd-Tab, devtools, another window) swallows the keyup that
      // would otherwise release the chord.
      applyPrecision(false)
      // The same blur also swallows the pointerup that would have closed an
      // in-flight press, and time keeps running while the window is away. Two
      // clicks either side of a trip to another application are not a
      // double-click however close together their timestamps land.
      multiClick.reset()
    }
    window.addEventListener('keydown', onPrecisionKey)
    window.addEventListener('keyup', onPrecisionKey)
    window.addEventListener('blur', onWindowBlurClearsPrecision)

    // A blur mid-hold (Cmd-Tab, an incoming call/notification on the phone
    // itself, devtools) swallows the pointerup/pointercancel that would
    // otherwise end the gesture — this is the final safety net
    // `engageTapeLoupeControls`'s own doc references: `cancelTapeLoupe` is
    // unconditional and idempotent, so this can never strand
    // `controls.enabled` at `false` regardless of what state the gesture
    // was actually in when the blur happened.
    function onWindowBlurClearsLoupe(): void {
      cancelTapeLoupe()
      // The same swallowed release would strand an armed click-drag-release
      // (and, for touch, the camera's switched-off controls).
      endDragCommit()
    }
    window.addEventListener('blur', onWindowBlurClearsLoupe)

    // ------------------------------------------------------------------ animation loop
    // On-demand pump (docs/design/v1.1-cycle.md, Lane F — "Render loop on
    // demand"): `render()` below no longer re-arms requestAnimationFrame
    // unconditionally. `renderScheduler` owns WHEN a frame is requested —
    // see its own doc for the full design — while `needsRender`/`changed`
    // here still decide what happens INSIDE one, exactly as before.
    let needsRender = true

    /**
     * One frame. `renderFrame` does the work and says whether something is
     * still animating; this wrapper ALWAYS hands the scheduler its
     * `onFrame`, even if a frame throws — otherwise an exception would leave
     * the scheduler believing a frame is still pending and no later
     * `scheduleRender()` could ever request another one (the old
     * free-running pump re-armed itself as its first statement, so it
     * never had this failure mode). A throwing frame does not re-arm on
     * its own; the next explicit `scheduleRender()` does.
     */
    function render(): void {
      let stillAnimating = false
      try {
        stillAnimating = renderFrame()
      } finally {
        renderScheduler.onFrame(stillAnimating)
      }
    }
    function renderFrame(): boolean {
      // A gesture that ended without a pointer move (a click that
      // committed, Esc) drops its reference edge.
      if (referenceEdge.current !== null) {
        if ((toolController.activeTool.referenceEdgeGesture?.() ?? null) === null) referenceEdge.clear()
        else syncReferenceEdgeShown()
      }
      // Shop Mode's isolate-fade opt-in (SceneRenderer.setHiddenFaded/
      // tickFades, driven by Viewport.setHidden's `{fadeMs}` option): a
      // single `Map.size` check that's always false outside Shop Mode, so
      // this costs nothing on the editor's own hot path. An opacity-only
      // change doesn't otherwise mark the scene dirty, so force a render
      // this frame while any tween is still in flight — `fadesActive` also
      // keeps the on-demand pump armed below until the tween settles.
      const fadesActive = sceneRenderer.tickFades(performance.now())
      if (fadesActive) needsRender = true
      // Tape loupe (round-3 playtest finding 4): force a render EVERY frame
      // while engaged, same idiom as `tickFades` above — the finger can
      // hold perfectly still (no pointermove of its own to `scheduleRender`
      // from), but the magnified copy still has to reflect whatever the
      // scene is doing right now (a live measurement readout, a theme
      // change, anything else that repaints). Free outside engagement: a
      // single phase check. `loupeEngaged` also keeps the pump armed below.
      const loupeEngaged = loupeState.phase === 'engaged'
      if (loupeEngaged) needsRender = true
      // `controls.enabled` only gates OrbitControls' OWN input listeners —
      // `update()` itself runs its full position/orientation recomputation
      // regardless, including an unconditional `camera.lookAt(controls.
      // target)` every call. A walkthrough tool (Position Camera/Look
      // Around/Walk, camera.md §4) disables `controls` specifically so it
      // can own the camera outright; calling `update()` anyway would silently
      // re-aim the camera at the stale `controls.target` every frame,
      // discarding the tool's own orientation on the very next repaint. Only
      // run it while controls actually own the camera.
      const changed = controls.enabled && controls.update()
      if (changed || needsRender) {
        // Clip planes follow the eye (cameraDepth.ts) — cheap: two
        // comparisons when nothing changed.
        applyClipPlanes()
        // effectiveDistance (not the raw controls distance) so this reacts to
        // an ortho zoom exactly like a perspective dolly would
        // (docs/design/camera.md §1 — CameraRig.effectiveDistance).
        const effDist = rig.effectiveDistance(controls.getDistance())
        // `worldPerPixel` callback is projection-agnostic — no
        // `instanceof PerspectiveCamera` guard needed on either side anymore.
        // Defined here (rather than just below, by updateDiskScale/
        // updateGripScale) so the guide-dash update can share it too.
        const worldPerPixelAt = (dist: number) => rig.worldPerPixel(dist, el.clientHeight)
        // Keep guide-line dashes screen-constant too, the same
        // screen-constant-pixel way the origin axes' negative halves are
        // (see SceneRenderer.updateGuideDashScale and clampOriginAxes above).
        syncGuides(effDist)
        // Billboard every annotation text quad + keep annotation colors
        // current for the resolved theme (docs/design/dimensions-text.md).
        // Reads `readAppliedTheme()` — a `dataset.theme` DOM read, NOT the
        // `currentTheme` cache above and NOT `getResolvedTheme()` — so it
        // stays correct across BOTH an explicit Settings > Theme change and
        // an OS-level `prefers-color-scheme` flip under 'auto' (the cache is
        // only refreshed by `subscribeTheme`'s explicit-change event and
        // would silently go stale on an OS flip; `getResolvedTheme()` would
        // stay correct but re-queries `matchMedia` every call, which is pure
        // per-frame waste — the same no-per-frame-waste rule as the fat-line
        // resolution cache below (updateFatLineResolutions's doc comment)).
        // `readAppliedTheme()` is just a DOM attribute read, so it pays
        // neither cost.
        const appliedTheme = readAppliedTheme()
        sceneRenderer.updateAnnotationBillboards(camera, el.clientWidth, el.clientHeight, appliedTheme)
        // X-ray and Wireframe edges follow the same applied theme (light
        // edges on the dark canvas); a no-op unless the theme changed.
        sceneRenderer.setEdgeTheme(appliedTheme)
        // Rotate/Protractor/Slice/SectionPlane's single-position preview
        // disks are virtual constructs too — keep them screen-constant the
        // same way (see RotateTool/ProtractorTool/SliceTool/
        // SectionPlaneTool.updateDiskScale, all built on
        // viewport/math.ts's screenConstantWorldHalfFromWorldPerPixel).
        // `worldPerPixelAt` is defined above, alongside the guide-dash update.
        const activeToolForScale = toolController.activeTool
        // Optional CALL (`?.()`), not an `in` check plus a cast. Both hooks are
        // declared optional on `Tool`, so this is fully type-checked against
        // that one declaration: a tool whose signature drifts is a compile
        // error, at the implementor AND here. The former shape — `'x' in tool`
        // narrowing plus `as {...}` — could not be checked at all, because the
        // asserted type was a hand-written duplicate of the interface's
        // signature that nothing kept in sync; that is precisely how
        // PositionTextureTool came to take a viewport height where the
        // callback arrives, sizing every pin to NaN. (`in` narrowing alone
        // does not satisfy the compiler here: it does not strip `undefined`
        // from an optional call signature, so it fails with TS2722 — hence the
        // optional call rather than a plain guarded invocation.)
        activeToolForScale.updateDiskScale?.(camera, worldPerPixelAt)
        // ScaleTool's grip markers are screen-constant size too, but each
        // grip needs its OWN world-space size (they sit at different
        // distances from the camera, unlike a single-position disk) — see
        // ScaleTool.updateGripScale. Called here, before renderer.render(),
        // so the scale takes effect on THIS frame's updateMatrixWorld pass.
        activeToolForScale.updateGripScale?.(camera, worldPerPixelAt)
        // DimensionTool/TextTool need the camera's actual view direction
        // (DimensionTool for `axisDimensionPlane`'s face-on candidate
        // scoring, annotationLayout.ts §3) — `onPointerMove`/`onPointerDown`
        // only carry a per-pixel cursor ray, never the camera itself, so
        // this is their one live feed for it, mirroring
        // updateDiskScale/updateGripScale's own pattern.
        activeToolForScale.updateCamera?.(camera)
        // The boundary pick ring's on-screen width follows the projection
        // (pickPolicy.ts `pickNudgeRad`); refreshed beside the camera feed so
        // a projection toggle reaches it before the next pick.
        setPickAperture(rig.apertureBasis(el.clientHeight), el.clientHeight)
        // Feed the shader grid the camera's current position so it can pick
        // the right cell-size decade per fragment; under parallel projection
        // every fragment must use the SAME (depth-independent) LOD instead
        // (see InfiniteGrid's uLodDistanceOverride doc comment).
        infiniteGrid.update(camera.position, rig.projection === 'parallel' ? effDist : null)
        // Orient the origin-axes gizmo to the document's current movable
        // drawing axes (tool-parity §4) before clamping — cheap, so this
        // runs unconditionally every frame rather than only on a change.
        updatePartAxesFrame()
        updateOriginAxesFrame(originAxes, wasmScene)
        // Re-clip the axis halves to the enlarged frustum (float64 — see
        // clampOriginAxes; the fat-line shader's own handling of extreme
        // segments is what shimmered).
        clampOriginAxes(originAxes, rig, el.clientHeight)
        // Fat-line resolutions (sketch edges, tool-preview rubber-bands) are
        // NOT refreshed here: LineMaterial's resolution uniform depends only
        // on the canvas size, so it's set at mount and on resize (see the
        // ResizeObserver below) through the fat-line material registry. The
        // old per-frame full-scene traverse walked every Object3D (thousands
        // on a large document) each orbit frame just to re-set an unchanged
        // uniform on a handful of materials.
        // Render stats (debug-log readout): only timed while the readout is
        // mounted — with it closed this is a single boolean check per
        // rendered frame. Read renderer.info right after render(), before
        // three.js auto-resets the per-frame counters on the next frame.
        // Mirror the session-geometry ghosts onto the sibling placements
        // (or drop the mirrors once the preview is empty) — after the tool's
        // own per-frame hooks above, so a ghost they moved is mirrored where
        // it is now.
        siblingPreview.sync()
        const statsActive = isRenderStatsActive()
        const renderStart = statsActive ? performance.now() : 0
        renderer.render(threeScene, camera)
        if (statsActive) {
          recordRender(renderer.info, performance.now() - renderStart)
        }
        // The view die follows the camera frame for frame.
        notifyCameraOrientation()
        // …and its pips follow the active tool's drawing plane.
        notifyDrawPlaneState()
        // Tape loupe copy (finding 4): MUST run synchronously right here,
        // immediately after `renderer.render()` and still inside this same
        // `render()` call — see `copyLoupeSource`'s own doc for why (no
        // `preserveDrawingBuffer`, so the drawing buffer's contents aren't
        // guaranteed to survive past this task).
        if (loupeState.phase === 'engaged') copyLoupeSource(loupeState.x, loupeState.y)
        needsRender = false
      }
      // Re-arm only while something is still actively animating —
      // OrbitControls damping in flight (`changed`), a fade tween, or the
      // loupe. A frame that rendered once and settled leaves the pump idle
      // until the next explicit `scheduleRender()`. (The 'change' event
      // OrbitControls dispatches from inside `controls.update()` above also
      // calls `scheduleRender()`/`request()` on its own — see
      // `attachControlsListeners` — so this is belt-and-suspenders for the
      // damping tail, not the only thing keeping it going; `request()` is
      // idempotent so the overlap is free.)
      return changed || fadesActive || loupeEngaged
    }
    const renderScheduler = new RenderScheduler(
      { requestFrame: (cb) => requestAnimationFrame(cb), cancelFrame: (h) => cancelAnimationFrame(h) },
      render,
    )
    renderScheduler.setVisible(document.visibilityState === 'visible')
    renderScheduler.request()

    function scheduleRender(): void {
      needsRender = true
      renderScheduler.request()
    }
    scheduleRenderRef.current = scheduleRender
    queueMutationReplayRef.current = queueMutationReplay

    // `document.visibilitychange`: hidden (backgrounded tab, minimized/
    // occluded window — WKWebView reports hidden in both cases) cancels any
    // pending frame and blocks further requests; visible re-requests one
    // explicitly (`setVisible(true)` alone does not — see RenderScheduler's
    // doc) so whatever was on screen when it was hidden is current again.
    function onVisibilityChange(): void {
      const visible = document.visibilityState === 'visible'
      renderScheduler.setVisible(visible)
      if (visible) scheduleRender()
    }
    document.addEventListener('visibilitychange', onVisibilityChange)

    // Low-level capture: camera state on every orbit/pan/zoom change, and
    // keys (Shift axis-lock, Esc/Enter/Del). All no-ops unless recording.
    // (Both this and `scheduleRender` are wired to `controls`' 'change' event
    // via `attachControlsListeners`, called once at controls-creation time
    // above and again by `toggleProjection` after it recreates `controls`.)
    function recordCameraInput(): void {
      if (!inputRecorder.isActive()) return
      // The ortho frustum height/zoom are additive and present only under
      // parallel projection (docs/design/camera.md §5) — the minimal pair
      // needed to reconstruct the orthographic frustum on replay; absent
      // under perspective, where no ortho frustum is in play.
      inputRecorder.recordCamera(
        [camera.position.x, camera.position.y, camera.position.z],
        [controls.target.x, controls.target.y, controls.target.z],
        [camera.up.x, camera.up.y, camera.up.z],
        rig.perspective.fov,
        rig.projection,
        rig.projection === 'parallel' ? rig.orthographic.top - rig.orthographic.bottom : undefined,
        rig.projection === 'parallel' ? rig.orthographic.zoom : undefined,
      )
    }
    function onKeyDownRecord(ev: KeyboardEvent): void {
      // Nor what is typed into Settings (a server's upload key).
      if (isViewerEvent(ev) || settingsPageOpen()) return
      inputRecorder.recordKey('keydown', ev)
    }
    function onKeyUpRecord(ev: KeyboardEvent): void {
      if (isViewerEvent(ev) || settingsPageOpen()) return
      inputRecorder.recordKey('keyup', ev)
    }
    window.addEventListener('keydown', onKeyDownRecord)
    const unsubscribeDecimalMark = subscribeEffectiveDecimalMark(() => cancelForMarkChange())
    window.addEventListener('keyup', onKeyUpRecord)

    // ------------------------------------------------------------------ context loss
    // WebKitGTK drops the GL context more readily than Chromium (suspend/resume,
    // GPU/driver reset). Without these handlers the canvas freezes grey with no
    // recovery. preventDefault on 'lost' lets the browser fire 'restored'; on
    // restore we rebuild GPU geometry — three does not re-upload buffers dropped
    // with the old context — and resume the loop.
    let contextLostOverlay: HTMLDivElement | null = null
    function onContextLost(ev: Event): void {
      ev.preventDefault()
      renderScheduler.cancel()
      console.warn('[viewport] WebGL context lost')
      if (contextLostOverlay === null) {
        contextLostOverlay = buildViewportOverlay(
          t`Rendering paused`,
          t`The graphics context was lost (this can follow sleep/resume or a driver reset on Linux). Recovering automatically when it returns…`,
        )
        el.appendChild(contextLostOverlay)
      }
    }
    function onContextRestored(): void {
      console.info('[viewport] WebGL context restored')
      if (contextLostOverlay !== null) {
        contextLostOverlay.remove()
        contextLostOverlay = null
      }
      // The old environment went with the context; the refresh asks anew.
      reflectionEnvironment.reset()
      sceneRenderer.refresh()
      needsRender = true
      renderScheduler.request()
    }
    renderer.domElement.addEventListener('webglcontextlost', onContextLost)
    renderer.domElement.addEventListener('webglcontextrestored', onContextRestored)

    // Low-level input capture. A no-op unless a recording is active, so
    // it costs nothing in normal use; coords are canvas-relative CSS px so replay
    // can dispatch synthetic events at the same place.
    function recordPointerInput(
      kind: 'pointermove' | 'pointerdown' | 'pointerup',
      ev: PointerEvent,
    ): void {
      if (!inputRecorder.isActive()) return
      const [px, py] = canvasPoint(ev)
      inputRecorder.recordPointer(kind, px, py, ev)
    }

    // ------------------------------------------------------------------ sketch-region hover probe
    // "Sketches are first-class interactable" — an idle cursor aimed at a
    // free-standing sketch's extrudable region previews the dock's Push/Pull
    // verb (App.tsx/ContextualDock.tsx), but ONLY while nothing is selected
    // (an explicit selection's dock always wins — the check here just avoids
    // paying for the ray-cast in that case too). Throttled + edge-detected by
    // SketchHoverGate so the wasm pick runs at most once per ~100ms and the
    // callback (-> React state) fires only on an actual transition.
    const hoverGate = new SketchHoverGate()
    // Shared "should the hover probe be suppressed right now" predicate —
    // explicit selection, a camera-nav tool, or an in-flight camera drag
    // (a stray middle-drag orbit while a non-camera tool is active —
    // cameraModeRef alone wouldn't catch that). Factored out of
    // `updateSketchHover` so `reevaluateHoverNow` (post-mutation re-poll,
    // below) shares the exact same rule instead of drifting from it.
    function isHoverPaused(): boolean {
      return selectedIdsRef.current.length > 0 || cameraModeRef.current || cameraDragActive
    }
    function pickSketchHover(ray: Ray): boolean {
      const pick = wasmScene.pick_sketch_region(
        ray.origin[0], ray.origin[1], ray.origin[2],
        ray.direction[0], ray.direction[1], ray.direction[2],
      )
      const hovering = pick !== undefined
      pick?.free()
      return hovering
    }
    function updateSketchHover(ray: Ray, ev: PointerEvent): void {
      const cb = onHoverSketchRegionChangeRef.current
      if (cb === undefined) return
      // Also paused on any button held (the same "mid-gesture" signal the
      // geometry-routing early-return below uses). Forces the state back to
      // false so a stale "hovering" can't stick through a drag the cursor
      // drifted away during.
      const paused = isHoverPaused() || (ev.buttons !== 0 && ev.button !== -1)
      if (paused) {
        const next = hoverGate.pause()
        if (next !== null) cb(next)
        return
      }
      const now = typeof performance !== 'undefined' ? performance.now() : Date.now()
      if (!hoverGate.shouldPoll(now)) return
      const next = hoverGate.update(pickSketchHover(ray))
      if (next !== null) cb(next)
    }

    /**
     * Re-evaluate the sketch-hover probe right now, against the last known
     * pointer position, instead of waiting for the next `pointermove`
     *. Called from
     * `handleSceneRefresh`, the one choke point every kernel-mutating path
     * (tool commits, boolean/group/delete, undo, redo, harness ops) already
     * funnels through.
     *
     * `hoverGate.reset()` clears the throttle clock (not the emitted state)
     * so this always re-polls immediately rather than being swallowed by the
     * normal ~100ms window — the whole point is that the document just
     * changed, so the last poll's result may already be stale.
     */
    function reevaluateHoverNow(): void {
      const cb = onHoverSketchRegionChangeRef.current
      if (cb === undefined) return
      hoverGate.reset()
      if (lastPointerNdcRef.current === null) {
        // No pointer has entered the viewport yet — nothing to re-pick against.
        const next = hoverGate.update(false)
        if (next !== null) cb(next)
        return
      }
      if (isHoverPaused()) {
        const next = hoverGate.pause()
        if (next !== null) cb(next)
        return
      }
      const { ndcX, ndcY } = lastPointerNdcRef.current
      const ray = makeWorldRay(ndcX, ndcY, camera)
      const next = hoverGate.update(pickSketchHover(ray))
      if (next !== null) cb(next)
    }

    // ------------------------------------------------------------------ pointer move (snap + cue)
    /** True once the inference tip was hidden for a held button; the next
     *  publishSnapCues re-arms it. Keeps the hide to one publish per press. */
    let tipHiddenForButton = false
    /** The snap the chip was last published for: a key that changes a tool's
     *  own chip words (`Tool.hoverHint`) republishes at it. */
    let lastPublishedSnap: Snap | null = null
    function hideTipForButton(): void {
      if (tipHiddenForButton) return
      tipHiddenForButton = true
      onInferenceChangeRef.current?.(null)
    }
    function onPointerMove(ev: PointerEvent): void {
      // Capture every raw move first (before any early-return) so low-level
      // replay reproduces the whole stack, camera-nav moves included.
      recordPointerInput('pointermove', ev)
      lastPointerClient.x = ev.clientX
      lastPointerClient.y = ev.clientY
      pointerInsideCanvas = true
      pointerRestClient.x = ev.clientX
      pointerRestClient.y = ev.clientY
      heldButtons = ev.buttons
      replayModifiersAfterBusy(ev)

      // Shift-fov drag owns the pointer for its whole gesture — armed at
      // pointerdown by onFovDragPointerDownCapture (camera-playtest2.md §3).
      if (fovDragState !== null) {
        updateFovDrag(ev)
        return
      }

      // Zoom Window owns the pointer for its whole gesture — see onPointerDown.
      if (zoomWindowActive) {
        updateZoomWindowDrag(ev)
        return
      }

      // NDC/ray math is cheap (no wasm calls) — compute it up front so both
      // the hover probe above and the geometry routing below share one ray,
      // and the probe still runs even when the early-returns below skip the
      // rest of this function (it has its own pause conditions).
      const [ndcX, ndcY] = pointerToNDC(ev, renderer.domElement)
      const ray = makeWorldRay(ndcX, ndcY, camera)
      // Remember where the pointer is, unconditionally, so a later document
      // mutation with no further pointer move (undo/redo/delete/tool-commit)
      // can still re-evaluate the hover probe via `reevaluateHoverNow` instead
      // of leaving it stale (see that function's doc comment).
      lastPointerNdcRef.current = { ndcX, ndcY }
      updateSketchHover(ray, ev)

      // In camera-nav mode, OrbitControls owns left-drag — skip geometry routing.
      if (cameraModeRef.current) {
        if (ev.buttons !== 0) hideTipForButton()
        clearAcquireHover()
        return
      }

      // Armed deferred-tap (Shop Mode's readOnly stand-in for the marquee,
      // above): only tracks whether the press has moved past the drag
      // threshold, so the pointerup handler knows whether to treat this as
      // a tap (resolve the deferred pick) or a drag (OrbitControls already
      // owns it via its own document-level listeners — this branch never
      // calls preventDefault/stopPropagation, so it never competes).
      // Scoped to the arming pointer (adversarial-review finding 4) — a
      // second finger's own move must fall through to normal routing below
      // rather than being read as this gesture's own move.
      if (deferredTapDrag !== null && ev.pointerId === deferredTapDrag.pointerId) {
        if ((ev.buttons & 1) === 0) {
          // The release happened outside our listeners (focus loss) — drop it.
          deferredTapDrag = null
        } else {
          const [px, py] = canvasPoint(ev)
          if (
            !deferredTapDrag.active &&
            Math.hypot(px - deferredTapDrag.startX, py - deferredTapDrag.startY) >= MARQUEE_DRAG_THRESHOLD_PX
          ) {
            deferredTapDrag.active = true
          }
          if (deferredTapDrag.active) {
            hideTipForButton()
            return
          }
        }
      }

      // Armed marquee: past the drag threshold the rubber-band owns the
      // pointer — update the rectangle and skip hover/snap work entirely.
      if (marqueeDrag !== null && ev.pointerId === marqueeDrag.pointerId) {
        if ((ev.buttons & 1) === 0) {
          // The button is already up, yet the release never reached us:
          // browsers can deliver a move carrying the updated button state
          // (and drop the pointer capture) ahead of the pointerup. Treat it
          // as the release it is — discarding the gesture here is what made
          // some drags vanish with nothing selected. A real focus loss is
          // handled by the window-blur listener instead.
          finishMarquee(ev)
        } else {
          const [px, py] = canvasPoint(ev)
          if (
            !marqueeDrag.active &&
            Math.hypot(px - marqueeDrag.startX, py - marqueeDrag.startY) >= MARQUEE_DRAG_THRESHOLD_PX
          ) {
            marqueeDrag.active = true
          }
          if (marqueeDrag.active) {
            hideTipForButton()
            updateMarqueeOverlay(px, py)
            return
          }
        }
      }

      // Armed click-drag-release (dragCommit.ts): only measures travel; the
      // tool keeps getting its ordinary moves below, so the rubber band and
      // inference follow the drag exactly as they follow a hover.
      // Another pointer's moves while one is drawing are stray (above): they
      // must not drag the preview over to the second finger.
      if (dragCommitGate.isArmed && ev.pointerId !== dragCommitGate.pointerId) return
      if (dragCommitGate.pointerId === ev.pointerId) {
        if ((ev.buttons & 1) === 0) {
          // The release happened outside our listeners (focus loss) — drop
          // it; the gesture simply continues click-click.
          endDragCommit()
        } else {
          const [px, py] = canvasPoint(ev)
          dragCommitGate.move(ev.pointerId, px, py)
        }
      }

      // Armed drag-to-move: past the threshold, hand the gesture to a
      // one-shot Move tool; while it runs, FALL THROUGH to normal routing so
      // the Move tool gets live snapped pointer moves (inference, axis
      // locks, Alt-copy all work exactly like a two-click Move).
      if (dragMove !== null) {
        if ((ev.buttons & 1) === 0) {
          // The release happened outside our listeners (focus loss) — drop it.
          abortDragMove()
        } else if (!dragMove.active) {
          const [px, py] = canvasPoint(ev)
          if (exceedsDragThreshold(dragMove.startX, dragMove.startY, px, py)) {
            dragMove.active = true
            beginDragMove(dragMove)
          }
        }
      }
      if (ev.buttons !== 0 && ev.button !== -1 && dragMove?.active !== true) {
        // Orbit, pan, or a press-and-drag in flight: the tip describes a
        // hover that is no longer true, so hide it (once) until the next hover.
        hideTipForButton()
        clearAcquireHover()
        return
      }

      // Armed annotation offset/leader drag: past the threshold, live-preview
      // the new placement and own the pointer entirely (no tool routing) —
      // committed as ONE kernel call on release (onPointerUp).
      if (annotationDrag !== null) {
        if ((ev.buttons & 1) === 0) {
          // The release happened outside our listeners (focus loss) — drop it.
          _cancelAnnotationDrag()
        } else {
          if (!annotationDrag.active) {
            const [px, py] = canvasPoint(ev)
            if (exceedsDragThreshold(annotationDrag.startX, annotationDrag.startY, px, py)) {
              annotationDrag.active = true
            }
          }
          if (annotationDrag.active) {
            const cursorWorld = _resolveAnnotationDragPoint(annotationDrag.snapshot, ray)
            if (cursorWorld !== null) _updateAnnotationDragPreview(annotationDrag.snapshot, cursorWorld)
            scheduleRender()
            return
          }
        }
      }

      // An orbit or pan with nothing armed: the pointer is turning the view,
      // not pointing at anything.
      if (leavesSnapToSettle()) {
        hideTipForButton()
        clearAcquireHover()
        return
      }

      const viewportH = el.clientHeight
      const basis = apertureBasis()

      // Cache for live re-lock after key events
      lastRayRef.current = { ray, viewportH, basis }

      const activeTool = toolController.activeTool
      // A screen-space drag tool (Look Around/Walk, camera.md §4 — see
      // Tool.onPointerRawMove's doc) has no world pick of its own: skip the
      // snap resolve entirely (a wasted wasm call every frame) rather than
      // resolving one nothing will read, which would otherwise leave a
      // stale/misleading inference cue floating over the scene while walking.
      const isRawDragTool = 'onPointerRawMove' in activeTool
      const constraint = !isRawDragTool && 'snapConstraint' in activeTool
        ? (activeTool as { snapConstraint(ray?: Ray): SnapConstraint | null }).snapConstraint(ray)
        : null
      const resolved = isRawDragTool
        ? { snap: null, fromKernel: false }
        : snapService.resolve(ray, viewportH, basis, constraint?.anchor, constraint?.lockAxis, constraint?.lockDirection, constraint?.constraintPlane, constraint?.offPlanePoints, undefined, constraint?.facesOnly, toolController.activeToolName === 'Select', constraint?.seeThroughPoints, constraint?.fallbackPlane)
      const rawSnap = resolved.snap
      // Select-only axis-kind exclusion under `readOnly` (shop-mode round-3
      // playtest finding 2) — see `excludeAxisSnapForSelect`'s doc. A no-op
      // for every other tool/name, including Tape Measure, which keeps the
      // full on-axis snap here and only loses the rendered guide LINE below.
      const snap = withReferenceEdge(activeTool, toolController.activeToolName === 'Select' ? excludeAxisSnapForSelect(rawSnap) : rawSnap, ray, viewportH)
      // Registered tools read their live modifiers off each event (Eraser's
      // Ctrl/Cmd crease).
      activeRegistration()?.reg.onPointer?.(activeTool, ev, 'move')
      // Before the move: a tool whose release was lost ends its press first.
      activeTool.onPointerButtons?.(ev.buttons)
      activeTool.onPointerMove(snap, ray)
      refreshAcquireHover(ray)
      if (isRawDragTool) {
        const [rawX, rawY] = canvasPoint(ev)
        ;(activeTool as {
          onPointerRawMove(xPx: number, yPx: number, buttons: number, mods: { shift: boolean }): void
        }).onPointerRawMove(rawX, rawY, ev.buttons, { shift: ev.shiftKey })
      }
      // The screen coordinate alongside the world move (Tool.onPointerScreenMove)
      // — only for REAL pointer events: the key router's re-hover after a
      // captured key replays the cached ray, not a pointer move.
      if ('onPointerScreenMove' in activeTool) {
        const [sx, sy] = canvasPoint(ev)
        ;(activeTool as { onPointerScreenMove(xPx: number, yPx: number): void }).onPointerScreenMove(sx, sy)
      }
      // `suppressAxisLine` (finding 2): Shop Mode shows no world axes, so the
      // dashed guide line CueLayer draws through an on-axis direction is
      // incoherent there — suppressed for every readOnly tool (Select's own
      // snap is already null by this point when it was axis-kind; Tape
      // Measure's isn't, so this is what actually hides ITS line while
      // leaving the snap — and therefore its SnapDot/tooltip — intact).
      const cueSnap = toolSnapForCues(snap, activeTool)
      cueLayer.update(cueSnap, readOnlyRef.current, getDrawingAxes(wasmScene))
      updatePointerCues(activeTool)
      scheduleRender()

      publishSnapCues(cueSnap, activeTool, ev.buttons, ray)

      // Tape loupe (round-3 playtest finding 4): keep the latest probe live
      // for whichever commit outcome eventually applies (armTapeLoupe's own
      // doc), and react to a slop break / drive the engaged overlay. A
      // no-op the instant `loupeState` is idle (every OTHER tool, and Tape
      // Measure outside a held press) — a single phase check. Also scoped
      // to the arming pointer (ADVERSARIAL-REVIEW finding 4, a different
      // finding from the one above despite the shared number — a second
      // finger's own move must not perturb a loupe it never armed).
      if (loupeState.phase !== 'idle' && ev.pointerId === loupePointerId) {
        const [px, py] = canvasPoint(ev)
        loupeProbeSnap = snap
        loupeProbeRay = ray
        loupeProbeFromKernel = resolved.fromKernel
        const wasArmed = loupeState.phase === 'armed'
        loupeState = loupeMove(loupeState, px, py)
        if (wasArmed && loupeState.phase === 'rejected') {
          // The hold broke before engaging — a real drag. In Shop Mode's
          // read-only parts inspector a drag is purely a CAMERA gesture
          // (orbit/pan), NEVER a point drop (shop-mode playtest: Tape "really
          // wants to be dropping points willy-nilly" — orbit/pan/zoom must
          // win a drag). Just stop the hold timer and get out of the way:
          // OrbitControls (never suppressed during `armed` — see
          // `engageTapeLoupeControls`'s own doc on why NOT here) takes the
          // rest of this drag, and the eventual release is a no-op for a
          // `rejected` phase (`onPointerUp`). This used to replay the press
          // as a committed point at the instant of rejection — that drop is
          // exactly what made the camera unusable in Tape mode.
          clearLoupeTimer()
        } else if (loupeState.phase === 'engaged') {
          updateLoupeOverlay(loupeState.x, loupeState.y, snap, resolved.fromKernel)
        }
      }
    }

    /** The effective snap for cue rendering (dashed guide line, chip, dot):
     * an active tool's own `lastSnap` (set inside the `onPointerMove` just
     * called) when it provides one and it's non-null, else the raw resolved
     * `snap`. A tool sometimes re-interprets the cursor after SnapService
     * hands it back a snap — DimensionTool's dimension-row alignment snap,
     * LineTool's from-point closing inference (LineTool.ts's module doc) —
     * and the cue must track what the tool actually used/drew, not
     * wherever SnapService originally landed. Every `lastSnap` producer
     * before LineTool's kept the SAME x/y/z as the raw snap (only
     * relabeling `kind`), so this was a no-op for them; it starts
     * mattering only for a tool whose `lastSnap` genuinely MOVES the point.
     */
    function toolSnapForCues(snap: Snap | null, activeTool: Tool): Snap | null {
      if (activeTool.hidesSnapCue?.() === true) return null
      if ('lastSnap' in activeTool) {
        const ls = (activeTool as { lastSnap: Snap | null }).lastSnap
        if (ls !== null) return ls
      }
      return snap
    }

    /** Status-bar text + the cursor-anchored inference chip/dot for a freshly
     * resolved snap. Shared by the pointer-move path and by anything that
     * re-resolves at the cached ray without a pointer move (the precision-mode
     * toggle) — those must refresh the readouts too, or the chip goes stale
     * and reports a snap that is no longer the winner. `snap` is expected to
     * already be the tool-preferred one (`toolSnapForCues`, applied by the
     * caller so it can share the same value with `cueLayer.update`). `ray`,
     * when given, lets the hover line name a component whose drawn line is
     * under the cursor: no snap names such a line. */
    function publishSnapCues(snap: Snap | null, activeTool: Tool, buttons = 0, ray?: Ray): void {
      lastPublishedSnap = snap
      tipHiddenForButton = false
      // A camera mode parks the controller on Select: publishing then would
      // rename the mode to Select and show Select's words beside the cursor.
      if (activeCameraTool !== null) return
      onStatusChangeRef.current?.(toolController.activeToolName, snap !== null ? snap.kind : null)

      // Inference tooltip chip + snap dot (Refinement B) —
      // container-relative screen coords so App.tsx can position DOM overlays
      // directly. These project the SNAP POINT's world position (not the raw
      // cursor), so the dot sits exactly on the inferred point and, crucially,
      // stays pinned there when the magnetic hysteresis in SnapService holds a
      // snap while the cursor drifts off it (that "resistance" is invisible if
      // the dot just tracks the cursor). snap.direction passes through
      // unprocessed for the tooltip to resolve its own axis/color.
      // A line drawn inside a component under the cursor: the component, as a
      // click on it selects. Asked BEFORE the snap's own object (a face the
      // line lies on or in front of), and answered even with no snap at all:
      // no snap names such a line, so the tip would otherwise read as bare
      // ground while a click selects the component.
      const placedRaw = ((): InstanceSketchPick | null => {
        if (
          ray === undefined || toolController.activeToolName !== 'Select' ||
          toolHasArmedGesture(activeTool) ||
          buttons !== 0 || dragMove !== null || marqueeDrag !== null || deferredTapDrag !== null
        ) {
          return null
        }
        // Not gated on read-only: a click in Shop Mode selects such a line
        // through the same resolver, so its hover cue (the dot and the chip's
        // kind) must show it; only the editor-style identification second
        // line below stays editor-only.
        return instanceSketchUnderRay(ray, selectionDeps())
      })()
      // A guide snap follows the click's own precedence
      // (`dispatchSelectPick`): a component's LINE beats the guide lying
      // along it, so the tip names the component, not the guide; a component
      // fill does not, so the guide keeps the tip.
      const guideSnap = snap?.kind === 'on-guide'
      const placed = placedRaw !== null && guideSnap && placedRaw.via !== 'edge' ? null : placedRaw
      if (snap === null && placed === null) {
        // A tool's own words beside the cursor (what a preview removes or
        // converts) show where no snap is: the chip is then only the words.
        const bareHint = activeTool.hoverHint?.() ?? null
        if (bareHint === null) {
          onInferenceChangeRef.current?.(null)
        } else {
          const box = renderer.domElement.getBoundingClientRect()
          onInferenceChangeRef.current?.({
            kind: 'on-face',
            screenX: lastPointerClient.x - box.left,
            screenY: lastPointerClient.y - box.top,
            hint: bareHint,
            bare: true,
          })
        }
      } else {
        const snapShown = snap !== null && !(guideSnap && placed !== null)
        const at = snapShown
          ? new THREE.Vector3(snap!.x, snap!.y, snap!.z)
          : new THREE.Vector3(placed!.point[0], placed!.point[1], placed!.point[2])
        const p = worldToPixels(at)
        onInferenceChangeRef.current?.({
          kind: snapShown ? snap!.kind : placed!.via === 'edge' ? 'on-edge' : 'on-face',
          screenX: p.x,
          screenY: p.y,
          direction: snapShown ? snap!.direction : undefined,
          frame: getDrawingAxes(wasmScene),
          projected: activeTool.snapProjected?.() ?? false,
          // A draw tool's drawing plane (view-die design §4): the ring
          // around the dot and the plane word on the chip.
          ...((): { plane?: InferencePlane } => {
            const plane = cursorPlaneOf(activeTool.drawPlaneState?.() ?? null)
            return plane === undefined ? {} : { plane }
          })(),
          // A tool's own hover guidance (Tool.hoverHint): the refusal a
          // click would toast, shown beside the cursor before the click.
          ...((): { hint?: string } => {
            const hint = activeTool.hoverHint?.() ?? acquireHoverLock
            return hint === null ? {} : { hint }
          })(),
          // Hover identification is a Select-only, idle-only second line.
          ...((): { object?: bigint; instance?: bigint } => {
            if (
              toolController.activeToolName !== 'Select' || readOnlyRef.current ||
              toolHasArmedGesture(activeTool) ||
              buttons !== 0 || dragMove !== null || marqueeDrag !== null || deferredTapDrag !== null
            ) {
              return {}
            }
            if (placed !== null) return { instance: placed.instance }
            return snap?.object !== undefined ? { object: snap.object, instance: snap.instance } : {}
          })(),
        })
      }
    }

    // ------------------------------------------------------------------ pointer down
    // --- construction-guide picking ---------------------------------
    const GUIDE_PICK_PX = 8
    const ANNOTATION_PICK_PX = 8

    function worldToPixels(p: THREE.Vector3): { x: number; y: number; behind: boolean } {
      const v = p.clone().project(camera)
      const w = renderer.domElement.clientWidth
      const h = renderer.domElement.clientHeight
      // `isBehindCamera` (cameraRig.ts) is projection-agnostic via
      // camera-space z — the old NDC `v.z > 1` check was a perspective-only
      // heuristic that inverts under orthographic projection (see its doc).
      return { x: (v.x * 0.5 + 0.5) * w, y: (-v.y * 0.5 + 0.5) * h, behind: isBehindCamera(p, camera) }
    }

    /** Nearest construction guide within GUIDE_PICK_PX of the NDC click, or null.
     * Hidden guides (View ▸ Guides off) are not pickable. */
    function pickGuide(ndcX: number, ndcY: number): bigint | null {
      if (!sceneRenderer.guidesGroup.visible) return null
      const w = renderer.domElement.clientWidth
      const h = renderer.domElement.clientHeight
      const clickX = (ndcX * 0.5 + 0.5) * w
      const clickY = (-ndcY * 0.5 + 0.5) * h
      let best: bigint | null = null
      let bestDist = GUIDE_PICK_PX
      const visDeps = drawnVisibilityDeps()
      /** Pixel distance of the first sample drawn unhidden, else Infinity. */
      const firstVisibleSamplePx = (samples: PickSample[]): number => {
        for (const sm of samples) if (drawnPointVisible(sm.point, visDeps)) return sm.px
        return Infinity
      }
      for (const id of wasmScene.guide_ids()) {
        const kind = wasmScene.guide_kind(id)
        const geom = wasmScene.guide_geometry(id)
        if (kind === undefined || geom === undefined) continue
        // A candidate's distance is that of its nearest sample (spot on the
        // guide within reach of the click) the camera actually draws
        // unhidden; with none it is not a candidate (drawnVisibility.ts).
        let d = Infinity
        if (kind === 'line') {
          // Clipped at the near plane, not sampled along the whole line:
          // zoomed in on a guide running into depth, its whole stretch on
          // screen lies next to the camera (screenPick.ts).
          d = firstVisibleSamplePx(guideLinePickSamples(camera, w, h, geom, clickX, clickY, bestDist))
        } else if (kind === 'point') {
          const [x, y, z] = geom
          const p = worldToPixels(new THREE.Vector3(x, y, z))
          if (p.behind) continue
          const px = Math.hypot(p.x - clickX, p.y - clickY)
          if (px < bestDist && drawnPointVisible([x, y, z], visDeps)) d = px
        } else {
          continue
        }
        if (d < bestDist) {
          bestDist = d
          best = id
        }
      }
      return best
    }

    /** The line a click on annotation `id` picks: the dimension line of a
     *  linear dimension, the leader of a radial dimension or a leader text.
     *  Null when the annotation is gone. */
    function annotationPickSegment(id: bigint): [V3, V3] | null {
      const kind = wasmScene.annotation_kind(id)
      if (kind === undefined) return null
      if (kind === 'linear') {
        const a = wasmScene.annotation_anchor_point(id, 0)
        const b = wasmScene.annotation_anchor_point(id, 1)
        const offset = wasmScene.annotation_offset(id)
        if (a === undefined || b === undefined || offset === undefined) return null
        return [
          [a[0] + offset[0], a[1] + offset[1], a[2] + offset[2]],
          [b[0] + offset[0], b[1] + offset[1], b[2] + offset[2]],
        ]
      }
      if (kind === 'radial') {
        const anchor = wasmScene.annotation_anchor_point(id, 0)
        const leaderDir = wasmScene.annotation_leader_dir(id)
        if (anchor === undefined || leaderDir === undefined) return null
        return [
          [anchor[0], anchor[1], anchor[2]],
          [anchor[0] + leaderDir[0], anchor[1] + leaderDir[1], anchor[2] + leaderDir[2]],
        ]
      }
      const anchor = wasmScene.annotation_anchor_point(id, 0)
      const offset = wasmScene.annotation_offset(id)
      if (anchor === undefined || offset === undefined) return null
      return [
        [anchor[0], anchor[1], anchor[2]],
        [anchor[0] + offset[0], anchor[1] + offset[1], anchor[2] + offset[2]],
      ]
    }

    /** Nearest annotation within ANNOTATION_PICK_PX of the NDC click, or null
     * (docs/design/dimensions-text.md — "annotations are pickable via
     * screen-space distance"). Tests the segment a real user would actually
     * click: the dimension line for a linear dimension, the leader for a
     * radial dimension or leader text — measured like a guide line in
     * `pickGuide` above (screenPick.ts), just against the annotation's own
     * two key points instead of a stretch of an infinite line. */
    function pickAnnotation(ndcX: number, ndcY: number): bigint | null {
      const w = renderer.domElement.clientWidth
      const h = renderer.domElement.clientHeight
      const clickX = (ndcX * 0.5 + 0.5) * w
      const clickY = (-ndcY * 0.5 + 0.5) * h
      let best: bigint | null = null
      let bestDist = ANNOTATION_PICK_PX
      const visDeps = drawnVisibilityDeps()
      for (const id of shownAnnotationIds(wasmScene)) {
        const seg = annotationPickSegment(id)
        if (seg === null) continue
        const [p0, p1] = seg
        let d = Infinity
        for (const sm of segmentPickSamples(camera, w, h, p0, p1, clickX, clickY, bestDist)) {
          if (drawnPointVisible(sm.point, visDeps)) {
            d = sm.px
            break
          }
        }
        if (d < bestDist) {
          bestDist = d
          best = id
        }
      }
      return best
    }

    function onPointerDown(ev: PointerEvent): void {
      recordPointerInput('pointerdown', ev)
      // Seed the mid-drag switch origin at the press too (a Shift pressed
      // before the first move must re-seed at the press point, not at
      // wherever the pointer last hovered). Every button — middle-drag
      // orbits switch as well.
      lastPointerClient.x = ev.clientX
      lastPointerClient.y = ev.clientY
      clearHostBuffer()
      if (ev.button !== 0) {
        // A press of another button (the right-button fly hold, a middle
        // orbit) sits between two left clicks and breaks any double-click
        // pairing, as it does natively. Fed to the tracker so a second
        // click at the same spot soon after a fly is a fresh click, not the
        // phantom half of a double-click that a tool like Line then drops.
        multiClick.press(ev)
        return
      }
      // A plugin command holds the document (docs/agents/PLUGINS.md
      // "Compounds"): a model tool starts no gesture.
      if (busyDropsToolInput()) {
        pulseBusy()
        return
      }
      // Adversarial-review finding 4: a second finger's own press must not
      // disturb a readOnly gesture (the tape loupe, or its Select-tool
      // `deferredTapDrag` stand-in) already armed by a DIFFERENT pointer —
      // without this, `armTapeLoupe`'s own defensive `cancelTapeLoupe()`
      // reset (or a bare re-assignment of `deferredTapDrag`) would silently
      // cancel/steal the first finger's still-live gesture the instant a
      // second finger touched down anywhere on the canvas. Ignored
      // entirely, not queued — Shop Mode's 3-tool registry has no
      // two-finger gesture of its own (pinch-zoom is OrbitControls' native
      // `touches.TWO` binding, untouched here), so a second touch during
      // either gesture is stray input. Always false in the editor
      // (`loupeState`/`deferredTapDrag` are readOnly-only state — module
      // doc), so this never changes editor behavior.
      if (
        (loupeState.phase !== 'idle' && ev.pointerId !== loupePointerId) ||
        (deferredTapDrag !== null && ev.pointerId !== deferredTapDrag.pointerId)
      ) {
        return
      }
      // The same rule for an armed click-drag-release (dragCommit.ts): while
      // one finger is drawing, another finger's press is stray input —
      // ignored entirely (no click, the gate stays armed, a touch press's
      // camera stays off) so the first finger's release still delivers.
      if (dragCommitGate.isArmed && ev.pointerId !== dragCommitGate.pointerId) return
      // Counted here, before any of the early returns below, so the sequence
      // reflects every primary press the canvas actually received rather than
      // only the ones that reach the tool-routing guard further down.
      const clickCount = Math.max(ev.detail, multiClick.press(ev))
      // Any primary press ends a click-drag-release still armed from an
      // earlier one (its release never reached us, or a second finger came
      // down); only the delivery further below can arm a new one.
      endDragCommit()
      // A Shift-fov drag is already armed by now — onFovDragPointerDownCapture
      // (an `el`-level capture-phase listener, wired further down) runs
      // BEFORE this bubble-phase handler and before OrbitControls' own
      // pointerdown handler for the very same event (see its doc). Nothing
      // left to do here but decline to fall through to camera-nav/geometry
      // routing below.
      if (fovDragState !== null) return
      // Zoom Window owns left-drag itself (a one-shot rectangle, not
      // OrbitControls' native orbit/pan/dolly) — checked before the
      // camera-nav early-return below so it isn't swallowed by it.
      if (zoomWindowActive) {
        beginZoomWindowDrag(ev)
        return
      }
      // In camera-nav mode, OrbitControls owns left-drag — skip geometry routing.
      if (cameraModeRef.current) return

      const [ndcX, ndcY] = pointerToNDC(ev, renderer.domElement)
      const ray = makeWorldRay(ndcX, ndcY, camera)
      const viewportH = el.clientHeight
      const basis = apertureBasis()

      // Record the press's modifier matrix so handleSelect (driven by the
      // tool's onSelect) combines this click with the selection the way the
      // held keys ask: replace / toggle (Shift) / add (Ctrl/⌘/Option) /
      // subtract (Shift + those).
      selectModeRef.current = selectModeFor(ev)
      // A triple-click on the Select tool widens a line/curve pick to its
      // whole connected island (SketchUp's "select all connected"). Armed
      // here, consumed by this press's own handleSelect (deferred to
      // pointerup at the top level); any press re-arms or clears it, so a
      // stale flag can never reach a later click.
      selectIslandOnPick = toolController.activeToolName === 'Select' && clickCount >= 3

      if (toolController.activeToolName === 'Select') {
        // A Select press (the start of a click, a drag-move, or a marquee)
        // ends the hover the tip described.
        if (!readOnlyRef.current) hideTipForButton()
        const [px, py] = canvasPoint(ev)
        const topLevel = activeContextRef.current.length === 0

        // A press directly on an annotation selects it and arms its own
        // offset/leader drag (docs/design/dimensions-text.md) — a thin
        // deliberate target, like a guide, but (unlike a guide) draggable in
        // place rather than only click-pickable. Skipped entirely under
        // `readOnly` (shop-mode playtest finding 1): the drag's RELEASE
        // commits a kernel mutation (`_commitAnnotationDrag`), and Shop Mode
        // has no chrome for annotation selection anyway (`onSelectAnnotation`
        // is one of the deliberately-unwired callbacks — see ShopApp.tsx's
        // own comment on its `Viewport` usage).
        if (!isModifiedSelectPress(ev) && !readOnlyRef.current) {
          const annotationId = pickAnnotation(ndcX, ndcY)
          if (annotationId !== null) {
            onSelectAnnotationRef.current?.(annotationId)
            const snapshot = readAnnotation(wasmScene, annotationId)
            if (snapshot !== null) {
              annotationDrag = { id: annotationId, snapshot, startX: px, startY: py, active: false }
              renderer.domElement.setPointerCapture(ev.pointerId)
            }
            scheduleRender()
            return
          }
        }

        // A press on a movable node arms DRAG-TO-MOVE: dragging past the
        // threshold hands the gesture to a one-shot Move (see beginDragMove),
        // a plain release still just selects (click ≠ drag). Shift presses
        // keep the additive-click/marquee path, and a press near a
        // construction guide keeps the guide's click priority. `readOnly`
        // (shop-mode playtest finding 1, CRITICAL) forces this branch off
        // entirely — a press on a part behaves exactly like a press on
        // empty space below: the SAME marquee-arm-or-immediate-pick path,
        // which never arms a Move gesture and so never reaches
        // `beginDragMove`/the kernel, not even transiently. Empirically (a
        // real touch tap on a part), that path is also what already lets
        // OrbitControls' own touch rotate take over a drag on empty space
        // (its `touches.ONE` binding is never nulled for Select — only
        // `mouseButtons.LEFT` is, which OrbitControls doesn't consult for
        // touch input at all, see `onFovDragPointerDownCapture`'s doc
        // comment on the same distinction) — so a drag that starts on a
        // part now orbits the camera instead of moving the part, matching
        // what a drag on empty space already does.
        const pressedNode = isModifiedSelectPress(ev) || pickGuide(ndcX, ndcY) !== null || readOnlyRef.current
          ? null
          : pickTransformableUnderCursor(ray)
        if (pressedNode !== null) {
          // In-context presses click-pick immediately (as they always have);
          // top level defers to pointerup like the marquee path.
          if (!topLevel) dispatchSelectPick(ndcX, ndcY, ray)
          dragMove = {
            startX: px,
            startY: py,
            pressRay: ray,
            nodes: dragMoveTargets(pressedNode, selectedIdsRef.current),
            guides: dragMoveGuides(pressedNode, selectedIdsRef.current, carriedGuidesRef.current),
            active: false,
            deferClick: topLevel,
          }
          // Track the drag even when it leaves the canvas.
          renderer.domElement.setPointerCapture(ev.pointerId)
          return
        }

        // Arm a marquee and DEFER the pick to pointerup — a drag becomes a
        // rubber-band selection (inside an editing context it sweeps what a
        // click can select there), a plain release runs the click-pick at the
        // release position. `readOnly` (Shop Mode has no contexts)
        // (shop-mode round-3 playtest finding 1) arms the lighter
        // `deferredTapDrag` instead of the real marquee — Shop Mode has no
        // multi-select, so the rubber-band overlay and its selection outcome
        // are meaningless clutter over what a drag here already does: orbit.
        // Nothing below calls preventDefault/stopPropagation on this
        // pointerdown, so OrbitControls' own listeners (registered
        // independently on the document, see `onPointerDown` in
        // OrbitControls.js) see the exact same gesture a press on empty
        // space already produces — this branch doesn't distinguish the two.
        if (topLevel || !readOnlyRef.current) {
          if (readOnlyRef.current) {
            deferredTapDrag = { startX: px, startY: py, active: false, pointerId: ev.pointerId }
          } else {
            marqueeDrag = { startX: px, startY: py, mode: selectModeFor(ev), active: false, crossing: false, pointerId: ev.pointerId }
          }
          // Track the drag even when it leaves the canvas.
          renderer.domElement.setPointerCapture(ev.pointerId)
        } else {
          dispatchSelectPick(ndcX, ndcY, ray)
        }
        return
      }

      const activeTool = toolController.activeTool

      // Round-3 playtest finding 4 (the Tape Measure loupe): under
      // `readOnly`, Tape Measure's own commit-on-press gesture (every click
      // stage fires `onPointerDown` immediately — TapeMeasureTool's module
      // doc) makes fat-finger placement unreliable. ARM the loupe state
      // machine instead of committing here — `armTapeLoupe` resolves and
      // caches this press's own snap/ray (what a rejected/quick-tap outcome
      // replays) and starts the hold timer; the eventual commit (quick tap,
      // slop-rejected drag, or an engaged release) happens in
      // `onPointerMove`/`onPointerUp` below, each calling `activeTool.
      // onPointerDown` itself exactly once, with whichever snap/ray that
      // outcome resolved to. Scoped to Tape Measure specifically (the only
      // OTHER tool `isToolSwitchAllowedUnderReadOnly` admits — Select
      // returns above, Orbit resets to Select and never reaches here).
      if (readOnlyRef.current && toolController.activeToolName === 'Tape Measure') {
        // Shop-mode playtest ("move a tape point"): a press landing ON an
        // existing measurement endpoint arms a GRAB — a held loupe then
        // re-places that endpoint instead of dropping a new point.
        const [gpx, gpy] = canvasPoint(ev)
        armTapeLoupe(ev, ray, viewportH, basis, hitTestTapeEndpoint(gpx, gpy))
        return
      }

      // The second pointerdown of a double-click is the phantom that precedes
      // the 'dblclick' event. For tools that finish on double-click (LineTool
      // ending a chain, PushPullTool repeating its last distance), skip
      // routing it so it can't place a spurious near-duplicate point or
      // free-commit at ~0 distance; the 'dblclick' handler runs onDoubleClick
      // instead. Distinct clicks always count 1, so normal point-by-point
      // drawing is unaffected at any cadence.
      //
      // The count is `max(ev.detail, tracker)` rather than `ev.detail` alone
      // because Chromium leaves `detail` at 0 on POINTER events — only its
      // MouseEvent-derived click/dblclick carry real counts — so this guard
      // never fired there, on the web app in Chrome/Edge and in the Windows
      // desktop shell's Chromium-based WebView2 alike. See `multiClick.ts` for
      // the measurement and for why the tracker is deliberately stricter than
      // the browsers' own double-click window. A browser that DOES report a
      // count still decides for itself, since its value wins the max.
      if (clickCount >= 2 && 'onDoubleClick' in activeTool) return

      // Paint tool modifiers (paint-tool design §1–2), all read live off this
      // pointerdown — the same idiom as the whole-object fill below. Alt is
      // read here too even though the cursor already tracks it continuously
      // (onAltKeyDown/onAltKeyUp below): belt-and-suspenders, and it keeps
      // every modifier read from one place. Shift wins over plain ⌘/Ctrl (Alt
      // wins over both, inside the tool itself) — Ctrl/Cmd+Shift replaces
      // within the object, ⌘/Ctrl alone still fills the whole object.
      if (activeTool instanceof PaintTool) {
        activeTool.setEyedropper(ev.altKey)
        if (ev.shiftKey) {
          activeTool.setReplaceScope(ev.metaKey || ev.ctrlKey ? 'object' : 'document')
          activeTool.setWholeObject(false)
        } else {
          activeTool.setReplaceScope(null)
          activeTool.setWholeObject(ev.metaKey || ev.ctrlKey)
        }
      }
      // Registered tools' live modifier reads at the press: Follow Me's
      // ⌘/Ctrl-click merged sweep (also read at the drag RELEASE below, so a
      // press-drag-release commit sees the modifier held at commit time),
      // Eraser's crease, Loft's Alt-click rail. Move's own copy modifier is a
      // durable TAP with no live "held right now" signal to reuse.
      activeRegistration()?.reg.onPointer?.(activeTool, ev, 'down')
      // (Move's/Rotate's copy mode is a durable Option/Ctrl TOGGLE handled in
      // MoveTool.onKey/onCtrlKeyUp (see `toggleCopyMode`) — no live
      // Alt/Ctrl-modifier tracking here.)

      const constraint = 'snapConstraint' in activeTool
        ? (activeTool as { snapConstraint(ray?: Ray): SnapConstraint | null }).snapConstraint(ray)
        : null
      const { snap: pressSnap } = snapService.resolve(ray, viewportH, basis, constraint?.anchor, constraint?.lockAxis, constraint?.lockDirection, constraint?.constraintPlane, constraint?.offPlanePoints, undefined, constraint?.facesOnly, toolController.activeToolName === 'Select', constraint?.seeThroughPoints, constraint?.fallbackPlane)
      // The click lands where the move showed it: on the reference edge's
      // parallel line when the cursor rides it.
      const snap = withReferenceEdge(activeTool, pressSnap, ray, viewportH)
      // The press is the first click, as always; the gate (dragCommit.ts)
      // only watches the tool's stage either side of it. Never under
      // `readOnly`: Shop Mode's only drawing-side tool, Tape Measure, has its
      // own loupe gesture above, and a drag there belongs to the camera.
      const [pressX, pressY] = canvasPoint(ev)
      // A second finger's press does not take over the first one's drag.
      if (ev.isPrimary || toolPressPointerId === null) toolPressPointerId = ev.pointerId
      const armedDrag = readOnlyRef.current
        ? (activeTool.onPointerDown(snap, ray), false)
        : dragCommitGate.press(activeTool, ev.pointerId, pressX, pressY, () => activeTool.onPointerDown(snap, ray))
      // The press began (or refused) a gesture: the face cue follows the
      // tool's answer at once (null once a pull is under way).
      updateFaceCue(activeTool)
      if (armedDrag) {
        // Track the drag even when it leaves the canvas, so its release
        // still reaches onPointerUp (the dragMove precedent).
        renderer.domElement.setPointerCapture(ev.pointerId)
        // A one-finger touch drag would otherwise also rotate the camera
        // (OrbitControls' `touches.ONE`); a drag that is drawing never
        // orbits. OrbitControls re-reads `enabled` on every move and its
        // pointerup ignores it, so switching it off mid-press is clean.
        if (ev.pointerType === 'touch' && controls.enabled) {
          controls.enabled = false
          dragCommitHoldsControls = true
        }
      }
      // Shop-mode playtest finding 3: touch has no hover, so `onPointerMove`
      // (the only other `publishSnapCues` caller) never runs before a plain
      // tap — SnapDot/InferenceTooltip would otherwise never appear at all
      // for a stationary tap, only during an actual drag. Gated on
      // `readOnly` so the editor (continuous mouse hover already publishes
      // this on every move leading up to the click) is untouched — this
      // would just be a harmless, redundant re-publish of the same snap
      // there, but the point is to keep this an opt-in seam, not to rely on
      // "harmless" reasoning about the shared path.
      if (readOnlyRef.current) publishSnapCues(snap, activeTool, 0, ray)
      // Walk's press-relative drag (camera.md §4) — see Tool.onPointerRawDown's doc.
      if ('onPointerRawDown' in activeTool) {
        const [rawX, rawY] = canvasPoint(ev)
        ;(activeTool as { onPointerRawDown(xPx: number, yPx: number): void }).onPointerRawDown(rawX, rawY)
        // Track the drag even when it leaves the canvas (same as
        // dragMove/marquee/Zoom Window above) — Look Around/Walk drive their
        // whole gesture off raw canvas-pixel deltas, so losing pointermove
        // the instant the cursor crosses the canvas edge would freeze the
        // camera mid-drag instead of merely clamping its input.
        renderer.domElement.setPointerCapture(ev.pointerId)
      }
    }

    // Double-click a node to enter its context (SketchUp-style).
    // At top level: enters the topmost ancestor group/instance/object.
    // Inside a group: enters the direct child of that group.
    // Inside an instance: enters the instance's definition for editing.
    /** Open the in-viewport text editor for a live annotation `id`
     * (double-click-to-edit, docs/design/dimensions-text.md): reads its full
     * current geometry (`readAnnotation`), stashes it as the pending edit
     * target, and asks the parent to render the editor at the label's
     * projected screen position, prefilled per `initialEditorText`. */
    function _openAnnotationEditorFor(id: bigint): void {
      const snapshot = readAnnotation(wasmScene, id)
      if (snapshot === null) return
      const initialText = initialEditorText(snapshot)
      pendingAnnotationEdit = { kind: 'edit', id, initialText }
      const worldPos = sceneRenderer.annotationTextWorldPosition(id)
      const p = worldPos !== null
        ? worldToPixels(new THREE.Vector3(worldPos[0], worldPos[1], worldPos[2]))
        : { x: el.clientWidth / 2, y: el.clientHeight / 2, behind: false }
      onOpenAnnotationEditorRef.current?.({
        id,
        screenX: p.x,
        screenY: p.y,
        initialText,
        placeholder: snapshot.kind === 'leader' ? t`Leader text…` : t`Override (blank = computed)`,
      })
    }

    function onDoubleClick(ev: MouseEvent): void {
      if (ev.button !== 0) return
      // Shop Mode read-only (shop-mode adversarial review, CRITICAL finding
      // 2): a complete no-op under `readOnly`. Every branch below either
      // opens the annotation text editor, hands off to the active tool's own
      // `onDoubleClick` (a mutation-capable hook — LineTool ending a chain,
      // etc.), or enters/exits a group/component EDIT SESSION — a real
      // document mutation with its own history entry (group-session.md), not
      // just a view-state toggle. ShopApp's own double-tap-zoom handles the
      // gesture's UX role in Shop Mode; context entry via sessions is purely
      // an editing concept with no read-only equivalent.
      if (readOnlyRef.current) return
      // Busy: no double click acts. Under a camera tool it would only enter
      // or leave a context, which is no camera move, so it says nothing.
      if (documentBusy()) {
        if (!cameraToolActive()) pulseBusy()
        return
      }
      const [ndcX, ndcY] = pointerToNDC(ev, renderer.domElement)
      const ray = makeWorldRay(ndcX, ndcY, camera)

      // A double-click directly on an annotation opens its text editor
      // (Select tool only — mirrors the annotation-drag priority check in
      // onPointerDown) instead of falling through to the tool/enter-context
      // gestures below.
      if (toolController.activeToolName === 'Select') {
        const annotationId = pickAnnotation(ndcX, ndcY)
        if (annotationId !== null) {
          _openAnnotationEditorFor(annotationId)
          return
        }
      }

      // A double-click on a piece of a drawn circle, arc, or polygon that other
      // drawing cuts into several runs selects the whole curve (the run under
      // the cursor is what the first click picked) instead of entering the
      // object. Any other double-click keeps its meaning.
      if (toolController.activeToolName === 'Select' && !isModifiedSelectPress(ev)) {
        const { snap: rawSnap } = snapService.resolve(
          ray, el.clientHeight, apertureBasis(),
          undefined, undefined, undefined, undefined, undefined, undefined, undefined, true,
        )
        const picked = resolveSelectableRef(excludeAxisSnapForSelect(rawSnap), ray, selectionDeps())
        const whole = picked !== null ? widenCurveRef(wasmScene, picked) : null
        if (whole !== null && whole !== picked) {
          onSelectRef.current?.(whole, 'replace')
          scheduleRender()
          return
        }
      }

      // Let the active tool consume the double-click first (e.g. LineTool
      // ending a chain) — only fall through to the default "enter context"
      // gesture below when the tool doesn't handle it (or isn't mid-gesture).
      const activeTool = toolController.activeTool
      if ('onDoubleClick' in activeTool) {
        const viewportH = el.clientHeight
        const basis = apertureBasis()
        const constraint = 'snapConstraint' in activeTool
          ? (activeTool as { snapConstraint(ray?: Ray): SnapConstraint | null }).snapConstraint(ray)
          : null
        const { snap } = snapService.resolve(ray, viewportH, basis, constraint?.anchor, constraint?.lockAxis, constraint?.lockDirection, constraint?.constraintPlane, constraint?.offPlanePoints, undefined, constraint?.facesOnly, toolController.activeToolName === 'Select', constraint?.seeThroughPoints, constraint?.fallbackPlane)
        const handled = (activeTool as { onDoubleClick(snap: Snap | null, ray: Ray): boolean }).onDoubleClick(snap, ray)
        if (handled) {
          scheduleRender()
          return
        }
      }

      // Opens what a click on `selectable` selects: an object context, a group
      // session or a component session.
      const enterSelectable = (selectable: NodeRef | null): void => {
        if (selectable !== null) {
          // A locked thing (or a shape also used inside a locked group) is
          // not opened for editing: say so, with Unlock (OW-1).
          const locked = lockHintFor(wasmScene, selectable, { shape: true })
          if (locked !== null) {
            handleToast(locked.message, locked.code)
            return
          }
          // Editing through a placement, a member has no context of its own:
          // entering one would lose which placement it is edited through.
          // The click has selected it, which is all there is to do.
          if (selectable.kind === 'object' && activeContextRef.current[activeContextRef.current.length - 1]?.kind === 'instance') return
          if (activeContextRef.current.length > 0) {
            // Already drilled into an object/K1-K2-instance context on top
            // of whatever session (if any) sits beneath it — the resolved
            // selectable can only be a plain object at this depth
            // (`resolvePickToSelectableUnscoped`'s in-context branches),
            // so this is always a further object-context push, same as
            // before groups/nested sessions existed.
            onEnterContextRef.current?.(selectable)
          } else if (selectable.kind === 'group') {
            // A group at the current depth opens a GROUP session
            // (docs/design/group-session.md) instead of a K1/K2 context
            // push — reachable even while another session is ALREADY
            // open (nesting: the kernel's LIFO stack composes group→
            // group→…→optionally one component at the very end), unlike
            // the old single-explode-session model where a session made
            // any further entry unreachable.
            runOpenGroupSession(selectable.id)
          } else if (selectable.kind === 'instance') {
            // A component instance opens an explode session — silently
            // falling back to the ordinary "enter this instance's edit
            // context" gesture (K1/K2) when the instance's pose can't
            // support one (non-uniform scale), or a sibling
            // placement sits inside a group. Works with a group session
            // already open beneath it now too — only ANOTHER component
            // frame already open (always innermost) refuses.
            openExplodeSessionOrFallback(selectable.id, selectable)
          } else {
            // A plain object at the current depth: an object-context push
            // is now allowed even while a session is open (design: it
            // sits logically inside the innermost frame).
            onEnterContextRef.current?.(selectable)
          }
        }
      }

      // A line drawn inside a component under the cursor is what the click
      // selected (the component, or the group around it): open that, through
      // the same branches as a solid hit, and let no solid behind the line
      // take the gesture or send it to the empty-space pop below. The probe
      // already leaves a line behind a face to the face.
      if (toolController.activeToolName === 'Select') {
        const placed = instanceSketchUnderRay(ray, selectionDeps())
        if (placed !== null) {
          enterSelectable(placed.ref)
          return
        }
      }

      const pick = wasmScene.pick_face(
        ray.origin[0], ray.origin[1], ray.origin[2],
        ray.direction[0], ray.direction[1], ray.direction[2],
      )
      if (pick !== undefined) {
        try {
          const objectId = pick.object()
          const instanceId = pick.instance()
          // Resolve to the selectable node in the current context (scoped
          // to the innermost session's own members, if one is open — a
          // double-click on a dimmed sibling outside the session must not
          // enter it), then enter it.
          const selectable = resolvePickToSelectable(
            wasmScene, objectId, activeContextRef.current, instanceId, sessionScopeFor(activeContextRef.current),
          )
          enterSelectable(selectable)
        } finally {
          pick.free()
        }
      } else if (!toolHasArmedGesture(toolController.activeTool)) {
        // A drawn line under the cursor is not empty space.
        if (toolController.activeToolName === 'Select') {
          const drawn = selectClickItem(ndcX, ndcY, ray)
          if (drawn !== null && drawn.item.kind !== 'annotation' && drawn.item.kind !== 'guide' && isDraftKind(drawn.item.kind)) return
        }
        // Double-click on empty space: pop the object context first if one
        // is open, else close the innermost session frame — one layer per
        // gesture (docs/design/group-session.md), mirroring the Escape
        // gesture's own layering below. Like Escape, this must NOT yank
        // anything out from under an armed tool gesture (adversarial-review
        // finding, the explode-session-only precedent this generalizes):
        // the double-click's own first click already went to the tool, so
        // closing here mid-gesture would fold state back between a
        // gesture's arm and its commit. An armed tool keeps the
        // double-click; the user cancels or commits first, then closes.
        if (activeContextRef.current.length > 0) {
          onExitContextRef.current?.()
        } else if (sessionStackRef.current.length > 0) {
          runCloseInnermostSession()
        }
      }
    }

    // The host's typed-value buffer (D44): typed-entry keys no tool takes.
    // `isCapturingInput` is true for the keys it edits while it is non-empty.
    let hostBuffer = ''
    const reportHostBuffer = (): void => {
      if (hostBuffer === '') {
        onMeasurementRef.current?.('')
        return
      }
      // typedValueUnusedMessage switches on the tool ID, so the fallback must
      // stay the ID, not the translated toolLabel(); the sentence it returns
      // is the translated part.
      // oxlint-disable-next-line lingui/no-unlocalized-strings -- tool ID, matched by typedValueUnusedMessage
      const toolId = lastAppliedToolNameRef.current ?? 'Select'
      onMeasurementRef.current?.(shownEntry(hostBuffer), {
        blocked: { code: 'TypedValueUnused', reason: typedValueUnusedMessage(toolId) },
      })
    }
    const clearHostBuffer = (): void => {
      if (hostBuffer === '') return
      hostBuffer = ''
      reportHostBuffer()
    }
    /** The most the host buffer holds: a longer entry means nothing. */
    const HOST_BUFFER_MAX = 24
    // Focus leaving the viewport (the window loses it, or another control
    // takes it) ends the typed entry, so Enter and digits are not swallowed
    // later, on a control that never saw them.
    const onHostBufferFocusIn = (ev: FocusEvent): void => {
      const t = ev.target as Node | null
      if (t !== null && !el.contains(t)) clearHostBuffer()
    }
    document.addEventListener('focusin', onHostBufferFocusIn)
    window.addEventListener('blur', clearHostBuffer)
    const hostBufferTakes = (key: string): boolean =>
      isTypedEntryKey(key) || key === 'Backspace' || key === 'Enter' || key === 'Escape'
    // ------------------------------------------------------------------ busy
    // While a plugin command holds the document (docs/design/lost-actions.md
    // D24 to D27) a model tool takes no input; a camera tool is untouched,
    // and so is mouse navigation. The store and the scene are both asked:
    // the kernel is held a moment before the store says so.
    function documentBusy(): boolean {
      return getBusy() !== null || wasmScene.busy()
    }
    /** Whether a camera tool is in hand. Orbit, Pan, Zoom and Zoom Window
     *  leave the controller on Select, so the requested name is asked, and
     *  a tool armed straight on the controller (a placement) overrides it. */
    function cameraToolActive(): boolean {
      const name = lastAppliedToolNameRef.current ?? 'Select'
      const held = toolController.activeToolName
      return CAMERA_TOOL_NAMES.has(name) && (held === name || held === 'Select')
    }
    function busyDropsToolInput(): boolean {
      return documentBusy() && !cameraToolActive()
    }
    /** The wait cursor: a class whose stylesheet rule beats the canvas's
     *  inline cursor, which stays the tool's own. */
    function syncWaitCursor(): void {
      el.classList.toggle('viewport-busy', getBusy() !== null && !cameraToolActive())
    }
    /** A key a model tool would have taken is dropped, with a pulse unless
     *  it is a modifier or a camera command's chord. */
    /** A focused button, link, select or ARIA control keeps the keys that
     *  move through or activate it. */
    function focusedControlOwnsKey(target: HTMLElement, key: string): boolean {
      if (target === el || target === renderer.domElement || target === document.body) return false
      if (!/^(Tab|Enter| |Arrow.*|Home|End|PageUp|PageDown)$/.test(key)) return false
      // Arrows, Home, End and Page keys belong to a focused control only when
      // it is a roving-focus widget; a plain button or link does not consume
      // them, so a model key pressed there must still pulse.
      if (/^(Arrow.*|Home|End|PageUp|PageDown)$/.test(key)) {
        return target.closest(
          '[role="tablist"], [role="tab"], [role="menu"], [role="menubar"], [role="menuitem"], [role="menuitemcheckbox"], [role="menuitemradio"], [role="listbox"], [role="option"], [role="tree"], [role="treeitem"], [role="slider"], [role="radiogroup"], [role="radio"], [role="spinbutton"], [role="grid"], select, input[type="range"], input[type="radio"]',
        ) !== null
      }
      return target.closest('button, a[href], select, summary, [role="button"], [role="treeitem"], [role="menuitem"], [role="tab"], [role="option"], [role="row"], [role="listitem"], [tabindex]') !== null
    }
    function dropToolKey(ev: KeyboardEvent): void {
      const target = ev.target as HTMLElement
      const isTyping = target.tagName === 'INPUT' || target.tagName === 'TEXTAREA' || target.isContentEditable
      const fieldOrDialogOwnsKeys = keyboardBelongsToFieldOrDialog(ev.target)
      // The page must not scroll on Space.
      // oxlint-disable-next-line lingui/no-unlocalized-strings -- KeyboardEvent.key identifier
      const onControl = focusedControlOwnsKey(target, ev.key)
      if (ev.key === ' ' && !isTyping && !fieldOrDialogOwnsKeys && !onControl) ev.preventDefault()
      if (ev.metaKey || ev.ctrlKey || BARE_MODIFIER_KEYS.has(ev.key)) return
      // Nothing was blocked for a key a field, a dialog or a focused control
      // owns, nor for the repeats of one already pulsed.
      if (fieldOrDialogOwnsKeys || onControl || ev.repeat) return
      if (isTyping && ev.key.startsWith('Arrow')) return
      const chord = ev.altKey ? null : chordFromEvent(ev, isMac)
      const command = chord === null ? undefined : commandForChord(chordToString(chord))
      if (command === undefined || busyBlocks(command, true)) pulseBusy()
    }
    function busyHasGestureToCancel(tool: Tool): boolean {
      return tool.busyCancels !== undefined ? tool.busyCancels() : gestureInFlight(tool)
    }
    /** Busy has begun: a gesture or typed entry in progress is cancelled, so
     *  that nothing is committed into a held document (D26). Writes nothing
     *  to the kernel. */
    function cancelForBusy(): void {
      if (cameraToolActive()) return
      cancelGesture(false)
    }
    /** The effective decimal mark changed: a buffer typed under the old one
     *  would now mean something else, so the gesture and every Viewport-level
     *  buffer go. */
    function cancelForMarkChange(): void {
      hostBuffer = ''
      fovEntryBuffer = null
      cancelGesture(true)
      refreshFovReadout()
    }
    /** Cancels the gesture or typed entry in progress, writing nothing to the
     *  kernel. `endWindows` also closes a finished shape's retype window. */
    function cancelGesture(endWindows: boolean): void {
      abortDragMove()
      clearMarquee()
      deferredTapDrag = null
      _cancelAnnotationDrag()
      cancelTapeLoupe()
      endDragCommit()
      ctrlTap.reset()
      modeModifierTap.reset()
      multiClick.reset()
      const active = activeRegistration()
      active?.reg.onWindowBlur?.(active.tool)
      const tool = toolController.activeTool
      // A one-shot placement ends the way Escape ends it, which hands the
      // tool back to Select; a bare cancel() would leave it armed and spent.
      if (tool instanceof LibraryPlaceTool || tool instanceof PlaceImageTool) {
        tool.onKey(new KeyboardEvent('keydown', { key: 'Escape' }))
      } else if (endWindows || busyHasGestureToCancel(tool)) {
        tool.cancel()
      }
      // A finished shape's post-commit retype window is not a gesture: a
      // cancel() would close it, so a tool without one is left as it is (D26, D40).
      // What was half typed into that window goes with the blanked box.
      ;(tool as { dropIdleEntry?: () => void }).dropIdleEntry?.()
      onMeasurementRef.current?.('')
      reportToolHint()
      updatePointerCues(toolController.activeTool)
      scheduleRender()
    }

    // ------------------------------------------------------------------ keyboard
    function onKeyDown(ev: KeyboardEvent): void {
      // Keystrokes inside an input-method composition are not commands
      // and must never reach a tool's typed buffer or its Enter/Escape
      // handling (docs/LOCALIZATION.md "Keyboard and input methods").
      if (isComposingKey(ev)) return
      // A plugin command holds the document: no tool key acts on it.
      if (busyDropsToolInput()) {
        dropToolKey(ev)
        return
      }
      // A typed value still in its box at the next edit was refused.
      if (ev.key === 'Enter') noteTypedAttempt()
      // What a typed entry is handed in place of `ev`: the key translated for
      // the decimal mark. Field guards and chords go on reading `ev`.
      const typedEv = typedKeyEvent(ev, effectiveDecimalMark()) as KeyboardEvent
      // Field of View typed entry (design §2) takes priority over everything
      // below while the Zoom camera mode is active and a digit has started
      // the buffer — mirrors how a real tool's capturesKey pre-empts the
      // bare-letter shortcuts further down.
      if (handleFovEntryKey(typedEv)) {
        scheduleRender()
        return
      }

      const isMod = ev.metaKey || ev.ctrlKey

      // The host buffer owns typed-entry keys, Backspace, Enter and Escape
      // while it is non-empty (D44); a focused field or dialog keeps its own.
      if (hostBuffer !== '' && !isMod && !ev.altKey && hostBufferTakes(typedEv.key) && !keyboardBelongsToFieldOrDialog(ev.target)) {
        if (ev.key === 'Escape') hostBuffer = ''
        else if (ev.key === 'Backspace') hostBuffer = hostBuffer.slice(0, -1)
        else if (ev.key !== 'Enter' && hostBuffer.length < HOST_BUFFER_MAX) hostBuffer += typedEv.key
        ev.preventDefault()
        reportHostBuffer()
        return
      }

      // Enter on an entry that does not read is not the tool's: nothing is
      // parsed, the armed gesture is not spent, and the box says why.
      if (ev.key === 'Enter' && !keyboardBelongsToFieldOrDialog(ev.target)) {
        const tool: Tool = toolController.activeTool
        const cls = tool.typedEntryClass?.()
        if (cls === 'invalid' || cls === 'unfinished') {
          ev.preventDefault()
          tool.showTypedEntry?.()
          scheduleRender()
          return
        }
      }

      // A key that commits or ends the gesture mid-drag (a typed Enter,
      // Escape) spends the armed click-drag-release (dragCommit.ts): the
      // release must not become one more click — Line's typed Enter commits
      // a segment and stays anchored, so the release would draw a second.
      if (
        dragCommitGate.isArmed && !isMod && (ev.key === 'Enter' || ev.key === 'Escape') &&
        !keyboardBelongsToFieldOrDialog(ev.target)
      ) {
        dragCommitGate.spend()
      }

      // Esc aborts an in-flight Shift-fov drag before anything else
      // (camera-playtest2.md §3) — restores MOUSE.DOLLY, no fov rollback
      // (see abortFovDrag's doc).
      if (ev.key === 'Escape' && fovDragState !== null) {
        abortFovDrag()
        return
      }

      // Esc cancels an in-flight Zoom Window drag before anything else — a
      // DIFFERENT drag state than the Select tool's marquee/drag-move below
      // (Zoom Window owns left-drag itself; see its mode-switch comment).
      if (ev.key === 'Escape' && zoomWindowDrag !== null) {
        abortZoomWindowDrag()
        return
      }

      // Esc cancels an in-flight marquee before anything else.
      if (ev.key === 'Escape' && marqueeDrag !== null) {
        clearMarquee()
        return
      }

      // Esc cancels an in-flight deferredTapDrag (readOnly's marquee stand-in)
      // the same way — no keyboard reaches Shop Mode in practice, but this
      // keeps the state machine consistent for any input source that can.
      if (ev.key === 'Escape' && deferredTapDrag !== null) {
        deferredTapDrag = null
        return
      }

      // Esc cancels an in-flight drag-to-move (before the context pop below,
      // so escaping a drag inside a group doesn't ALSO exit the group).
      if (ev.key === 'Escape' && dragMove !== null) {
        abortDragMove()
        return
      }

      // Esc cancels an in-flight annotation offset/leader drag, discarding
      // the preview without committing anything.
      if (ev.key === 'Escape' && annotationDrag !== null) {
        _cancelAnnotationDrag()
        return
      }

      // An armed 3D Text placement takes Escape before isolation or an open
      // context does: one Esc cancels it.
      if (ev.key === 'Escape' && toolController.activeTool instanceof TextPlaceTool && !keyboardBelongsToFieldOrDialog(ev.target)) {
        const textTool = toolController.activeTool
        textTool.onKey(ev)
        updatePointerCues(textTool)
        scheduleRender()
        return
      }

      // Esc ends view-only isolation ("Show everything") — unless a tool
      // gesture is armed, which consumes the key first (below). Isolation
      // outranks popping an editing context: it is the outermost, most
      // recently asked-for view state.
      if (ev.key === 'Escape' && isolationCtl.state() !== null && !toolHasArmedGesture(toolController.activeTool) && !modalDialogIsOpen()) {
        clearIsolation()
        return
      }

      // Esc: an armed gesture (Move/Rotate/Scale/PushPull/FollowMe/Offset/
      // Slice mid-drag, or a draw tool's anchored chain — anything reporting
      // `capturingInput() === true`) consumes the key itself FIRST, before
      // the context pop below ever runs. Without this check, popping the
      // context first would silently retarget an armed gesture: the Viewport
      // pushes the new (shallower) EditContext into the still-armed tool via
      // `applyEditContext`/`setEditContext` (which does NOT re-check here —
      // see `editContextEq` in tools/types.ts), so completing the gesture
      // would commit under the wrong context instead of being cleanly
      // cancelled by the Escape the user actually pressed. Only when the
      // tool has nothing armed does Escape fall through to its traditional
      // meaning of popping one level off the context path.
      if (ev.key === 'Escape' && activeContextRef.current.length > 0 && !modalDialogIsOpen()) {
        const activeTool = toolController.activeTool
        if (toolHasArmedGesture(activeTool)) {
          activeTool.onKey(ev)
          // A draw tool's plane may have changed under a still cursor: replay
          // its hover so the cue, the snap dot's ring and the chip's plane
          // word follow at once, as after any idle key.
          if (followsViewPlane(activeTool)) reResolveAtHeldPointer()
          updatePointerCues(activeTool)
          scheduleRender()
          return
        }
        // Leaving a context is not a camera move.
        if (documentBusy()) {
          pulseBusy()
          return
        }
        onExitContextRef.current?.()
        return
      }

      // Escape closes the INNERMOST open session frame — reached only once
      // the branch above found no object/K1-K2-instance context to pop
      // first (docs/design/group-session.md: pop the object context, else
      // close the innermost frame — one layer per Escape), with the same
      // armed-gesture priority.
      if (ev.key === 'Escape' && sessionStackRef.current.length > 0 && !modalDialogIsOpen()) {
        const activeTool = toolController.activeTool
        if (toolHasArmedGesture(activeTool)) {
          activeTool.onKey(ev)
          // A draw tool's plane may have changed under a still cursor: replay
          // its hover so the cue, the snap dot's ring and the chip's plane
          // word follow at once, as after any idle key.
          if (followsViewPlane(activeTool)) reResolveAtHeldPointer()
          updatePointerCues(activeTool)
          scheduleRender()
          return
        }
        if (documentBusy()) {
          pulseBusy()
          return
        }
        runCloseInnermostSession()
        return
      }

      // If the active tool is capturing input (e.g. MoveTool VCB), route
      // non-modifier keys to it BEFORE the tool-switch shortcuts so that digit
      // keys feed the VCB rather than switching tools. Esc is intentionally
      // allowed through so cancel always works (the tool handles it too).
      // A tool with per-key capture (Tool.capturesKey) narrows this to the
      // keys its buffer actually needs — Move's armed ×N / /N window must
      // never eat Space (always reset-to-Select) or the letter shortcuts.
      const fieldOrDialogOwnsKeys = keyboardBelongsToFieldOrDialog(ev.target)
      // Ctrl/Cmd+Enter is Follow Me's own: it commits a typed partial sweep
      // merged with the path's solid. No command is bound to it.
      // oxlint-disable-next-line lingui/no-unlocalized-strings -- a key and a tool id
      if (isMod && ev.key === 'Enter' && !fieldOrDialogOwnsKeys && toolController.activeToolName === 'Follow Me') {
        ev.preventDefault()
        toolController.activeTool.onKey(ev)
        scheduleRender()
        return
      }
      if (!isMod && ev.key !== 'Escape' && !fieldOrDialogOwnsKeys) {
        const activeTool = toolController.activeTool
        const toolEv = typedKeyEvent(ev, effectiveDecimalMark(), activeTool) as KeyboardEvent
        const captures = 'capturesKey' in activeTool
          ? (activeTool as { capturesKey(key: string): boolean }).capturesKey(toolEv.key)
          : 'capturingInput' in activeTool &&
            (activeTool as { capturingInput(): boolean }).capturingInput()
        if (captures) {
          activeTool.onKey(toolEv)
          ev.preventDefault()
          scheduleRender()

          // Live re-lock: re-resolve snap with the updated constraint so the
          // lock / distance display updates immediately without waiting for the
          // next pointer move.
          const cached = lastRayRef.current
          if (cached !== null) {
            const constraint = 'snapConstraint' in activeTool
              ? (activeTool as { snapConstraint(ray?: Ray): SnapConstraint | null }).snapConstraint(cached.ray)
              : null
            const { snap: keySnap } = snapService.resolve(cached.ray, cached.viewportH, cached.basis, constraint?.anchor, constraint?.lockAxis, constraint?.lockDirection, constraint?.constraintPlane, constraint?.offPlanePoints, undefined, constraint?.facesOnly, undefined, constraint?.seeThroughPoints, constraint?.fallbackPlane)
            const snap = withReferenceEdge(activeTool, keySnap, cached.ray, cached.viewportH)
            activeTool.onPointerMove(snap, cached.ray)
            // Only Tape Measure's VCB reaches this under `readOnly` (Select
            // has none) — `suppressAxisLine` keeps its on-axis snap fully
            // functional while hiding the incoherent guide line, same as
            // the pointer-move path.
            const cueSnap = toolSnapForCues(snap, activeTool)
            cueLayer.update(cueSnap, readOnlyRef.current, getDrawingAxes(wasmScene))
            // Off the canvas nothing is hovered: the replay above must not
            // leave a face-lighting tool with a hover the pointer is not on.
            if (!pointerInsideCanvas && hoversFace(activeTool)) activeTool.onPointerLeave?.()
            updatePointerCues(activeTool)
            // The snap dot's ring and the chip's plane word follow a re-lock
            // at once — while the pointer is still over the canvas (off it,
            // the chip is gone and a stale ray must not bring it back).
            if (pointerInsideCanvas) publishSnapCues(cueSnap, activeTool)
          }
          return
        }
      }

      const target = ev.target as HTMLElement
      const isTyping = target.tagName === 'INPUT' || target.tagName === 'TEXTAREA' || target.isContentEditable
      // A typed-entry key nothing takes (no tool capture, no binding, not a
      // camera tool) starts the host buffer, shown blocked (D44).
      if (
        !isMod && !ev.altKey && !isTyping && !fieldOrDialogOwnsKeys && isTypedEntryKey(typedEv.key) &&
        !cameraToolActive()
      ) {
        const chord = chordFromEvent(ev, isMac)
        if (chord === null || commandForChord(chordToString(chord)) === undefined) {
          hostBuffer = typedEv.key
          ev.preventDefault()
          reportHostBuffer()
          return
        }
      }
      // A keymap command's chord (keymap/: the tool letters, Space, the
      // digits, Delete, …) never reaches the tool — the app's keymap
      // dispatcher runs it; tools' onKey treats bare letters as typed
      // measurement input, so "r" would otherwise also land in a buffer.
      // Space is swallowed here too so the page never scrolls on it.
      if (!isMod && !ev.altKey && !isTyping && !fieldOrDialogOwnsKeys) {
        const chord = chordFromEvent(ev, isMac)
        if (chord !== null && commandForChord(chordToString(chord)) !== undefined) {
          // oxlint-disable-next-line lingui/no-unlocalized-strings -- KeyboardEvent.key identifier
          if (ev.key === ' ') ev.preventDefault()
          return
        }
      }

      // A registered tool may take Cmd/Ctrl+A (Fillet arms every sharp edge
      // of the solid under the cursor).
      if (isMod && !ev.shiftKey && !ev.altKey && ev.key.toLowerCase() === 'a' && !isTyping) {
        const active = activeRegistration()
        if (active?.reg.onSelectAllChord?.(active.tool) === true) {
          reportToolHint()
          scheduleRender()
        }
      }

      // Mod-combos never reach the tool: tools' onKey treats bare letters
      // as VCB length input, so an unhandled chord like Ctrl+K (palette) or
      // Ctrl+C would otherwise append its letter to a mid-entry buffer
      // ("5" → "5k") and wedge it. Tools only consume plain keys.
      // Arrow keys while a text field has focus are caret/list navigation
      // (command palette results, rename inputs), not tool input — with the
      // idle plane lock they would otherwise silently re-aim the next draw
      // gesture from inside an unrelated text box.
      if (isTyping && ev.key.startsWith('Arrow')) return
      if (!isMod && (ev.key === 'Escape' || !fieldOrDialogOwnsKeys)) {
        const activeTool = toolController.activeTool
        activeTool.onKey(typedEv)
        // The idle arrow-key plane lock (design §5.2/§6) toggles here — the
        // capturing branch above only runs once a gesture has anchored, so
        // this is where a lock's ON/OFF/switch needs its own re-poll. For a
        // tool that follows the view, a full replay at the held pointer,
        // not just the cue: a lock released with the cursor still hands the
        // plane back to inference, whose patch and hint are only recomputed
        // by a hover. Any other tool gets only the cue re-poll: replaying
        // its hover after a key would re-run `onPointerMove` where the
        // cursor rests in whatever state the key left it — Follow Me's
        // Escape mid-drag backs up to profile-pick and would re-hover the
        // path under the cursor, dropping the armed profile's verdict.
        if (followsViewPlane(activeTool)) {
          reResolveAtHeldPointer()
        } else {
          updatePointerCues(activeTool)
        }
        // A tool may have restyled its gizmo in response (e.g. Rotate /
        // Protractor / Slice locking the axis with Shift or an arrow during
        // the idle/hover phase, before capturingInput() is true). The
        // capturing branch above schedules its own render; this fallthrough
        // must too, or that change wouldn't repaint until the next pointer
        // move. The render loop is on-demand, so a spurious schedule on an
        // ignored key just skips one idle frame — cheap.
        scheduleRender()
        // What the tool says beside the cursor may have changed with the key
        // (a commit ends the preview whose words were up).
        if (pointerInsideCanvas && activeTool.hoverHint !== undefined) publishSnapCues(lastPublishedSnap, activeTool)
      }
    }

    // Pointerup completes the Select tool's deferred press: a no-drag release
    // replays the press as the usual click-pick (guide first, then the tool's
    // pick chain); a dragged release commits the marquee selection. Every
    // OTHER tool is click-based (a press arms, a SECOND press commits) and
    // needs nothing here beyond input recording — EXCEPT a tool that opts in
    // via the optional `Tool.onPointerUp` hook (Follow Me's drag-to-partial-
    // sweep, E4 — see the interface doc for why click-move-click alone can't
    // express that gesture), dispatched first and independently of the
    // Select-only `dragMove`/`marqueeDrag` state below.
    /** Completes the armed marquee press (a click-pick when it never became a
     * drag) at the event's position. Shared by pointerup and the early-release
     * move path in onPointerMove. */
    function finishMarquee(ev: PointerEvent): void {
      if (marqueeDrag === null) return
      const drag = marqueeDrag
      clearMarquee()

      // The tool changed mid-drag (keyboard shortcut) — drop the gesture.
      if (toolController.activeToolName !== 'Select') return

      if (!drag.active) {
        // A plain click: run the pick chain at the RELEASE position — if the
        // camera moved between press and release (scroll zoom, inertia), the
        // pick lands on what is visibly under the cursor now.
        const [ndcX, ndcY] = pointerToNDC(ev, renderer.domElement)
        dispatchSelectPick(ndcX, ndcY, makeWorldRay(ndcX, ndcY, camera))
        return
      }

      const [px, py] = canvasPoint(ev)
      const rect = normalizedRect(drag.startX, drag.startY, px, py)
      // Drag direction picks the mode: L→R window, R→L crossing (SketchUp).
      const mode: MarqueeMode = px >= drag.startX ? 'window' : 'crossing'
      const refs = computeMarqueeSelection(rect, mode)
      // An empty plain marquee clears the selection, like clicking air; a
      // modified one leaves it alone (mergeSelection's per-mode rule).
      onSelectManyRef.current?.(refs, drag.mode)
      scheduleRender()
    }
    function onPointerUp(ev: PointerEvent): void {
      recordPointerInput('pointerup', ev)
      if (ev.button !== 0) return
      // A stray pointer's release while another is drawing (see the press
      // guard in onPointerDown): ignored, and kept out of the multi-click
      // tracker, whose open press is the drawing pointer's.
      if (dragCommitGate.isArmed && ev.pointerId !== dragCommitGate.pointerId) return
      // Closes the press counted in onPointerDown. Recorded before any of the
      // early returns below for the same reason the press is: a release
      // consumed by a camera or FOV drag still ends that press, and a press
      // that travelled must break the click run rather than leave a stale
      // anchor for the next one to pair with.
      multiClick.release(ev)
      // Shift-fov drag owns the pointer for its whole gesture — see
      // onPointerDown. Scoped to the arming pointer (findings 1+2,
      // camera-playtest2 DELTA review): an unrelated pointer's OWN release
      // still falls into this branch (a drag stays "owned" until its own
      // pointer's exit) but must not commit someone else's gesture —
      // `finishFovDrag` no-ops for the wrong pointerId.
      if (fovDragState !== null) {
        finishFovDrag(ev.pointerId)
        return
      }
      // Zoom Window owns the pointer for its whole gesture — see onPointerDown.
      if (zoomWindowActive) {
        finishZoomWindowDrag(ev)
        return
      }
      // The release of a press made before the document was held. It ends
      // the press, so a gesture still armed is cleared rather than left to
      // follow the pointer with no button down.
      if (busyDropsToolInput()) {
        abortDragMove()
        clearMarquee()
        deferredTapDrag = null
        endDragCommit()
        return
      }
      // Tape loupe release (round-3 playtest finding 4) — owns this
      // pointer's release completely once armed. Scoped to the arming
      // pointer (ADVERSARIAL-REVIEW finding 4 — a different finding from
      // the one above despite the shared number): an unrelated pointer's
      // own release must not resolve/cancel a loupe it never armed — it
      // falls through to the checks below instead, all of which are no-ops
      // for it too (loupeState is Tape-Measure-only, so `deferredTapDrag`/
      // `dragMove`/`marqueeDrag` are all guaranteed null while it's active),
      // landing on the harmless bare `return` at the very end.
      //
      // `armed` (never engaged, never rejected) is a plain quick tap:
      // commits at the ORIGINAL press position (`loupePressSnap`/
      // `loupePressRay`) — ADVERSARIAL-REVIEW finding 6: this used to reuse
      // `loupeProbeSnap`/`loupeProbeRay` here too, which `onPointerMove`
      // keeps overwriting on every move regardless of phase (armTapeLoupe's
      // own doc), so ordinary touch jitter during a quick tap could commit
      // a DIFFERENT snap than the one under the finger at touch-down —
      // contradicting both this comment's own "plain quick tap" framing and
      // a normal (non-loupe) tap's press-time semantics. `engaged` is the
      // fine-positioned hold this gesture exists for — that one legitimately
      // commits the LIVE probe (the whole point of holding still to fine-
      // tune). `rejected` has nothing left to do: it already committed at
      // the moment of rejection, in `onPointerMove`.
      if (loupeState.phase !== 'idle' && ev.pointerId === loupePointerId) {
        const priorPhase = loupeState.phase
        clearLoupeTimer()
        if (priorPhase === 'engaged') restoreLoupeControls()
        hideLoupeOverlay()
        loupeState = LOUPE_IDLE
        loupePointerId = null
        loupeGrabEndpoint = null
        if (priorPhase === 'engaged') {
          commitTapeLoupePoint(loupeProbeSnap, loupeProbeRay)
        } else if (priorPhase === 'armed') {
          commitTapeLoupePoint(loupePressSnap, loupePressRay)
        }
        return
      }
      if (!cameraModeRef.current) {
        const activeTool = toolController.activeTool
        // A live read at the RELEASE too (see the onPointerDown wiring's doc)
        // — a press-drag-release's merge decision is whatever is held at the
        // commit, not the arming press.
        activeRegistration()?.reg.onPointer?.(activeTool, ev, 'up')
        if ('onPointerUp' in activeTool) {
          const [ndcX, ndcY] = pointerToNDC(ev, renderer.domElement)
          const ray = makeWorldRay(ndcX, ndcY, camera)
          const constraint = 'snapConstraint' in activeTool
            ? (activeTool as { snapConstraint(ray?: Ray): SnapConstraint | null }).snapConstraint(ray)
            : null
          const { snap } = snapService.resolve(ray, el.clientHeight, apertureBasis(), constraint?.anchor, constraint?.lockAxis, constraint?.lockDirection, constraint?.constraintPlane, constraint?.offPlanePoints, undefined, constraint?.facesOnly, toolController.activeToolName === 'Select', constraint?.seeThroughPoints, constraint?.fallbackPlane)
          ;(activeTool as { onPointerUp(snap: Snap | null, ray: Ray): void }).onPointerUp(withReferenceEdge(activeTool, snap, ray, el.clientHeight), ray)
          scheduleRender()
        }
      }

      // Click-drag-release (dragCommit.ts): the release of a press that
      // started a participating tool's gesture and travelled past the drag
      // threshold is that gesture's second click, resolved and delivered
      // exactly as the press path delivers a click. A short press is left
      // alone — the gesture continues click-click.
      if (dragCommitGate.pointerId === ev.pointerId) {
        const activeTool = toolController.activeTool
        const [px, py] = canvasPoint(ev)
        const delivered = dragCommitGate.release(activeTool, ev.pointerId, px, py, () => {
          const [ndcX, ndcY] = pointerToNDC(ev, renderer.domElement)
          const ray = makeWorldRay(ndcX, ndcY, camera)
          const constraint = 'snapConstraint' in activeTool
            ? (activeTool as { snapConstraint(ray?: Ray): SnapConstraint | null }).snapConstraint(ray)
            : null
          const { snap } = snapService.resolve(ray, el.clientHeight, apertureBasis(), constraint?.anchor, constraint?.lockAxis, constraint?.lockDirection, constraint?.constraintPlane, constraint?.offPlanePoints, undefined, constraint?.facesOnly, toolController.activeToolName === 'Select', constraint?.seeThroughPoints, constraint?.fallbackPlane)
          activeTool.onPointerDown(withReferenceEdge(activeTool, snap, ray, el.clientHeight), ray)
        })
        releaseDragCommitControls()
        if (delivered) {
          // A delivered drag is never half of a double-click, whatever the
          // multi-click tracker's own (wider, for touch) slop made of it.
          multiClick.reset()
          updatePointerCues(activeTool)
          scheduleRender()
        }
        return
      }

      // Annotation drag release: an ACTIVE drag commits the new offset/
      // leader placement in ONE kernel call at the release position; a
      // sub-threshold release is a plain click — the annotation was already
      // selected at the arming press, nothing further to do.
      if (annotationDrag !== null) {
        const ad = annotationDrag
        annotationDrag = null
        if (ad.active) {
          const [ndcX, ndcY] = pointerToNDC(ev, renderer.domElement)
          const ray = makeWorldRay(ndcX, ndcY, camera)
          const cursorWorld = _resolveAnnotationDragPoint(ad.snapshot, ray)
          _commitAnnotationDrag(ad.id, ad.snapshot, cursorWorld)
          scheduleRender()
        } else {
          _clearAnnotationDragPreview()
        }
        return
      }

      // Drag-to-move release: an ACTIVE drag commits the Move at the release
      // position (the same second click a two-click Move would get, honoring
      // any live axis lock), then springs back to Select. A sub-threshold
      // release is a plain click — top level runs the deferred click-pick;
      // in-context the press already picked.
      if (dragMove !== null) {
        const dm = dragMove
        dragMove = null
        if (dm.active) {
          const tool = toolController.activeTool
          if (
            tool.name === 'Move' &&
            'capturingInput' in tool &&
            (tool as { capturingInput(): boolean }).capturingInput()
          ) {
            const [ndcX, ndcY] = pointerToNDC(ev, renderer.domElement)
            const ray = makeWorldRay(ndcX, ndcY, camera)
            const constraint = 'snapConstraint' in tool
              ? (tool as { snapConstraint(ray?: Ray): SnapConstraint | null }).snapConstraint(ray)
              : null
            const { snap } = snapService.resolve(ray, el.clientHeight, apertureBasis(), constraint?.anchor, constraint?.lockAxis, constraint?.lockDirection, constraint?.constraintPlane, constraint?.offPlanePoints, undefined, constraint?.facesOnly, undefined, constraint?.seeThroughPoints, constraint?.fallbackPlane)
            tool.onPointerDown(withReferenceEdge(tool, snap, ray, el.clientHeight), ray)
          }
          // (If the tool is no longer mid-gesture — a VCB Enter or Esc ended
          // the move mid-drag — there is nothing to commit here.)
          // oxlint-disable-next-line lingui/no-unlocalized-strings -- tool names are identifiers
          switchToolRef.current?.('Select')
          return
        }
        if (dm.deferClick && toolController.activeToolName === 'Select') {
          const [ndcX, ndcY] = pointerToNDC(ev, renderer.domElement)
          dispatchSelectPick(ndcX, ndcY, makeWorldRay(ndcX, ndcY, camera))
        }
        return
      }

      // `readOnly`'s deferredTapDrag stand-in (shop-mode round-3 playtest
      // finding 1): a plain release resolves the tap-pick exactly like the
      // marquee's own `!active` branch below; an active (past-threshold)
      // release commits nothing — the gesture was an orbit the whole time,
      // owned entirely by OrbitControls, so there's no selection outcome to
      // apply here. Scoped to the arming pointer (ADVERSARIAL-REVIEW
      // finding 4): an unrelated pointer's own release must not resolve a
      // tap-pick (or clear the state) for a press it never made — it falls
      // through to the bare `marqueeDrag === null` return below instead
      // (marqueeDrag is always null while readOnly, per its own arm site).
      if (deferredTapDrag !== null && ev.pointerId === deferredTapDrag.pointerId) {
        const drag = deferredTapDrag
        deferredTapDrag = null
        if (toolController.activeToolName !== 'Select') return
        if (!drag.active) {
          const [ndcX, ndcY] = pointerToNDC(ev, renderer.domElement)
          dispatchSelectPick(ndcX, ndcY, makeWorldRay(ndcX, ndcY, camera))
        }
        return
      }

      finishMarquee(ev)
    }
    function onPointerCancel(ev: PointerEvent): void {
      recordPointerInput('pointerup', ev)
      heldButtons = 0
      // A real pointer-capture loss (OS gesture interruption, etc.) — abort
      // the fov drag exactly like Escape/focus-loss (camera-playtest2.md
      // §3), scoped to the arming pointer (findings 1+2, camera-playtest2
      // DELTA review): this listener fires for EVERY pointer's own cancel,
      // so an unrelated pointer's cancellation must not end someone else's
      // still-armed drag.
      abortFovDrag(ev.pointerId)
      clearMarquee()
      if (toolPressPointerId === ev.pointerId) {
        toolPressPointerId = null
        // No release will come for a tool that commits on one (Follow Me).
        const cancelTool = toolController.activeTool
        if ('onPointerCancel' in cancelTool) {
          (cancelTool as { onPointerCancel(): void }).onPointerCancel()
          scheduleRender()
        }
      }
      reportToolHint()
      if (dragCommitGate.pointerId === ev.pointerId) endDragCommit()
      // Both scoped to the arming pointer too (ADVERSARIAL-REVIEW finding
      // 4) — this listener fires for every pointer's own cancel, same as
      // `abortFovDrag`'s own reasoning just above, so an unrelated
      // pointer's cancellation must not end a gesture it never armed.
      if (deferredTapDrag !== null && ev.pointerId === deferredTapDrag.pointerId) deferredTapDrag = null
      if (loupeState.phase !== 'idle' && ev.pointerId === loupePointerId) cancelTapeLoupe()
      abortDragMove()
      if (zoomWindowDrag !== null) {
        // Mirrors abortDragMove's own precedent: an ACTIVE (past-threshold)
        // gesture cancelled mid-flight still springs back to Select — the
        // one-shot is consumed by starting the drag, not only by finishing
        // it — while a bare armed-but-not-yet-dragging press quietly drops
        // (the user never left the idle Zoom Window state in any visible way).
        const wasActive = zoomWindowDrag.active
        zoomWindowDrag = null
        marqueeOverlay.style.display = 'none'
        if (wasActive) onToolRevertedRef.current?.()
      }
      _cancelAnnotationDrag()
    }
    // Each routed event may advance (or cancel) the active tool's gesture —
    // wrap the handlers so the status-bar hint is re-polled after every one,
    // whichever early-return path the handler took.
    const onPointerMoveTracked = (ev: PointerEvent) => { onPointerMove(ev); reportToolHint() }
    // A press or release (and a key, below) can also start or end the
    // gesture, or change the selection, that decides what a click would
    // pick up — re-poll the hover highlight too.
    const onPointerDownTracked = (ev: PointerEvent) => {
      // A press with no move before it (a touch tap) is where the pointer
      // now is: the hover re-poll after it must ask there.
      const [ndcX, ndcY] = pointerToNDC(ev, renderer.domElement)
      lastPointerNdcRef.current = { ndcX, ndcY }
      heldButtons = ev.buttons
      onPointerDown(ev)
      reportToolHint()
      refreshAcquireHover()
    }
    const onPointerUpTracked = (ev: PointerEvent) => {
      heldButtons = ev.buttons
      onPointerUp(ev)
      if (ev.pointerId === toolPressPointerId) toolPressPointerId = null
      reportToolHint()
      refreshAcquireHover()
    }
    const onDoubleClickTracked = (ev: MouseEvent) => { onDoubleClick(ev); reportToolHint() }
    const onKeyDownTracked = (ev: KeyboardEvent) => {
      // While the Settings page covers the window no key is the viewport's
      // or the tool's.
      if (isViewerEvent(ev) || settingsPageOpen()) return
      onKeyDown(ev)
      reportToolHint()
      // Typing in a dock or panel field is not a viewport key: no re-pick
      // per keystroke (whatever it commits re-polls through the selection).
      if (!isTextFieldFocused()) refreshAcquireHover()
    }
    renderer.domElement.addEventListener('pointermove', onPointerMoveTracked)
    // Pointer presence for the held-pointer replay (`pointerInsideCanvas`).
    const onCanvasPointerEnter = (ev: PointerEvent) => {
      pointerInsideCanvas = true
      pointerRestClient.x = ev.clientX
      pointerRestClient.y = ev.clientY
    }
    const onCanvasPointerLeave = (ev: PointerEvent) => {
      // A dwell started over an edge near the rim must not end off canvas.
      referenceEdge.cancelDwell()
      pointerRestClient.x = ev.clientX
      pointerRestClient.y = ev.clientY
      if (leftCanvasBounds(ev.clientX, ev.clientY, renderer.domElement.getBoundingClientRect())) pointerInsideCanvas = false
      // Nothing is hovered any more: the tool drops its hover memo
      // (Tool.onPointerLeave), the status bar and the drawing-plane patch
      // re-poll (a draw tool's idle patch was hover; a lock's, a pin's or a
      // gesture's stays), and the chip goes.
      const leftTool = toolController.activeTool
      leftTool.onPointerLeave?.()
      reportToolHint()
      updatePointerCues(leftTool)
      scheduleRender()
      onInferenceChangeRef.current?.(null)
      refreshAcquireHover()
    }
    renderer.domElement.addEventListener('pointerenter', onCanvasPointerEnter)
    renderer.domElement.addEventListener('pointerleave', onCanvasPointerLeave)
    renderer.domElement.addEventListener('pointerdown', onPointerDownTracked)
    renderer.domElement.addEventListener('pointerup', onPointerUpTracked)
    renderer.domElement.addEventListener('pointercancel', onPointerCancel)
    const onWindowBlurMarquee = (): void => { if (marqueeDrag !== null) { clearMarquee(); reportToolHint() } }
    window.addEventListener('blur', onWindowBlurMarquee)
    renderer.domElement.addEventListener('dblclick', onDoubleClickTracked)
    window.addEventListener('keydown', onKeyDownTracked)

    // ------------------------------------------------------------------ Fly (docs/design/fly-navigation.md)
    // Hold the right button on the canvas to fly under ANY tool (§3.1): the
    // mouse looks (§3.2), W A S D / Q E move (§3.3), the wheel sets the
    // speed, Shift sprints. Camera ▸ Fly LATCHES the same flight on for
    // trackpads (§10): the keys move, a two-finger scroll looks, a pinch
    // (ctrl+wheel in every engine) sets the speed, Escape latches off, and a
    // right-button hold inside a latched flight behaves exactly like the
    // hold. Neither is a tool or a mode the tool stack knows about: the
    // active tool keeps the left button and its gesture throughout (§3.6).
    //
    // The cursor is hidden and frozen for the duration (`flyCursorLock.ts`,
    // §10 "Cursor lock"): a long look never walks it off the window edge,
    // the latched mode looks with the mouse or a trackpad finger with no
    // button held, and the cursor comes back where it was hidden — at the
    // press for a hold, at the view center for a latched flight. Look reads
    // the raw movement while locked. Where no lock can be had (an older
    // shell, iPadOS) a latched flight looks with a two-finger scroll and a
    // hold looks by the captured drag, as before; where the browser takes
    // the lock away with focus intact (its own Escape, which Chromium
    // consumes before the page sees the key) a latched flight ends, since
    // Escape is how a latched flight ends; a focus loss just unlocks, and
    // a click on the view locks again.
    //
    // OrbitControls is disabled for the duration exactly as the walkthrough
    // tools disable it, and re-enabled on release with its target re-seeded
    // ahead of the eye (§3.1). Every frame that moves the camera re-resolves
    // the tool at the last pointer position so its preview follows the view
    // (`reresolveToolAtPointer`, which a middle-button orbit shares). A left
    // press or release while the right button is held — which the Pointer
    // Events spec delivers as a CHORDED `pointermove` carrying the changed
    // `button`, never as a `pointerdown`/`pointerup` — is re-synthesized
    // into the tool's own down/up path, or a click made while flying would
    // never reach the tool at all.
    //
    // Keys are consumed in a window CAPTURE listener while engaged, so the
    // bare-letter tool shortcuts (Q Rotate, S Scale, A Arc) in App.tsx and
    // the arrow-key axis locks in `onKeyDown` never see them (§3.6); keyup
    // is always processed and never consumed, so a key that went down
    // before engagement cannot stick. Space and Escape are left alone
    // during a hold (Space still returns to Select, Escape still cancels the
    // tool's gesture); Escape latches a latched flight off. A window blur
    // ends every hold and stops every key — the same posture as the
    // `onWindowBlurClears…` handlers above.
    const flight = new FlyIntegrator()
    let flyPointerId: number | null = null
    let flyPrevButtons = 0
    let flyLookX = 0
    let flyLookY = 0
    let flyYaw = 0
    let flyPitch = 0
    let flyRaf: number | null = null
    let flyLastFrameMs = 0
    let flyState: FlyState = { mode: 'off', speedText: '', locked: false, canLock: false }
    /** The pointer whose left press was consumed to re-lock a latched
     * flight; its release is consumed too, or Select's click-pick (a
     * pointerup path) would fire on a click that was never a pick. */
    let flyLockClickPointerId: number | null = null
    let flyLockLossTimer: number | null = null
    /** Screen minus client, from the last pointer event over the view:
     * the shell warps in screen coordinates (the page's own
     * `screenX`/`screenY` frame is the one that accounts for WebKit's
     * content inset under the title bar). Null until a pointer event has
     * been seen; the fallback derives it from the window's chrome. */
    let flyScreenOffset: { x: number; y: number } | null = null
    const cursorLock = new FlyCursorLock({
      provider: chooseFlyCursorLockProvider({
        isTauri,
        isMac,
        hasPointerLock: typeof renderer.domElement.requestPointerLock === 'function',
      }),
      target: renderer.domElement,
      document,
      shell: (locked, x, y) => import('@tauri-apps/api/core').then(({ invoke }) => invoke<boolean>('set_fly_cursor_lock', { locked, x, y })),
      onChange: onFlyCursorLockChange,
    })
    cursorLock.attach()

    function flyEngaged(): boolean {
      return flyHold || flyLatched
    }

    function pitchFromForwardV(forward: WalkV3): number {
      const len = Math.hypot(forward[0], forward[1], forward[2])
      if (len < 1e-9) return 0
      return Math.asin(Math.min(1, Math.max(-1, forward[2] / len)))
    }

    /** Read yaw/pitch from the LIVE camera. Called before every look delta
     * and every frame step, not just at engagement, so anything else that
     * writes the camera mid-flight — a Look Around drag chorded onto the
     * hold, a Scene, a standard view — is continued from, never undone by
     * the next fly write. */
    function flySeedFromCamera(): void {
      const f = currentForward()
      flyYaw = headingFromForward(f)
      flyPitch = pitchFromForwardV(f)
    }

    function reportFly(): void {
      const mode: FlyMode = flyHold ? 'hold' : flyLatched ? 'latched' : 'off'
      const next: FlyState = {
        mode,
        speedText: mode === 'off' ? '' : formatFlySpeed(flight.baseSpeedMps, getLengthSystem()),
        locked: cursorLock.locked,
        canLock: cursorLock.available,
      }
      const prev = flyState
      if (next.mode === prev.mode && next.speedText === prev.speedText && next.locked === prev.locked && next.canLock === prev.canLock) return
      flyState = next
      onFlyChangeRef.current?.({ ...next })
    }
    function onFlyCursorLockChange(locked: boolean, unexpected: boolean): void {
      // The browser took the lock away while the window kept focus: its
      // own Escape exit. Chromium consumes that keydown before the page
      // sees it, so this is the only sign of it — and Escape ends a
      // latched flight. A focus loss merely unlocks (the blur handler
      // releases first, so a loss that follows a blur is never
      // "unexpected"); the focus check is deferred a tick in case a
      // browser reports the loss before the blur that caused it.
      if (!locked && unexpected && flyLatched) {
        if (flyLockLossTimer !== null) clearTimeout(flyLockLossTimer)
        flyLockLossTimer = window.setTimeout(() => {
          flyLockLossTimer = null
          if (flyLatched && !cursorLock.locked && document.hasFocus()) setFlyLatched(false)
          else reportFly()
        }, 0)
      }
      reportFly()
    }
    function noteFlyScreenOffset(ev: PointerEvent): void {
      flyScreenOffset = { x: ev.screenX - ev.clientX, y: ev.screenY - ev.clientY }
    }
    /** A client point in the page's screen frame, for the shell's warp. */
    function flyScreenPoint(clientX: number, clientY: number): { x: number; y: number } {
      const off = flyScreenOffset ?? {
        x: window.screenX + (window.outerWidth - window.innerWidth),
        y: window.screenY + (window.outerHeight - window.innerHeight),
      }
      return { x: clientX + off.x, y: clientY + off.y }
    }
    function flyViewCenterScreen(): { x: number; y: number } {
      const r = el.getBoundingClientRect()
      return flyScreenPoint(r.left + r.width / 2, r.top + r.height / 2)
    }

    function syncWalkthroughToolFromCamera(): void {
      const t = toolController.activeTool
      if ('syncFromCamera' in t) (t as { syncFromCamera(): void }).syncFromCamera()
    }

    /**
     * Re-run the active tool's pointer-move at the LAST pointer position
     * against the camera as it is NOW (§3.6): a camera moving under a
     * stationary cursor — a fly frame, a middle-button orbit — otherwise
     * leaves the rubber band, the push/pull preview, and the inference chip
     * computed for the old view until the next real move. The same resolve
     * and cue update as the live re-lock after a captured key, and skipped
     * in the same states where the pointer path itself skips snapping
     * (camera-nav tools, an in-flight marquee/drag), exactly like
     * `applyPrecision`. Screen-space drag tools (Look Around/Walk) have no
     * world pick to redo.
     */
    function reresolveToolAtPointer(): void {
      const ndc = lastPointerNdcRef.current
      if (ndc === null) return
      if (cameraModeRef.current || marqueeDrag !== null || deferredTapDrag !== null || dragMove !== null) return
      if (fovDragState !== null || zoomWindowActive || annotationDrag !== null) return
      if ('onPointerRawMove' in toolController.activeTool) return
      resolveToolAtPointerNdc(ndc)
      reportToolHint()
    }
    /** OrbitControls 'change' while a pointer-driven orbit/pan is live —
     * the middle-button orbit's share of the §3.6 fix (registered in
     * `attachControlsListeners`). Pointer-gated so a wheel dolly, a Scene
     * tween, or the damping tail after release doesn't re-resolve.
     *
     * With no gesture armed there is no preview to keep up, only a cue. Where
     * a snap costs more than the frame has (`SnapService.isCostly`), the cue
     * is taken down for the drag and resolved once when the camera settles. */
    function reresolveToolDuringCameraDrag(): void {
      if (cameraPointerDown && !flyEngaged() && !leavesSnapToSettle()) reresolveToolAtPointer()
    }
    /** Whether a snap wanted during a camera drag is left for the settled
     *  camera (see above); takes its cue down when it is. */
    function leavesSnapToSettle(): boolean {
      if (!(cameraDragActive || scrollGesture.active || deviceNavigator?.moving === true) || !snapService.isCostly() || toolHasArmedGesture(toolController.activeTool)) return false
      if (!snapOwedAtSettle) cueLayer.update(null)
      snapOwedAtSettle = true
      return true
    }

    /** Pose the camera from the flight's eye and yaw/pitch, and let
     * everything that depends on the camera follow: the inactive rig camera
     * (`applyWalkthroughPose`), a walkthrough tool's base pose, the tool
     * preview under a stationary cursor, the input recorder, drift
     * detection. */
    function flyApplyPose(eye: WalkV3, reresolve = true): void {
      applyWalkthroughPose(eye, forwardFromYawPitch(flyYaw, flyPitch))
      syncWalkthroughToolFromCamera()
      if (reresolve) reresolveToolAtPointer()
      recordCameraInput()
      noteCameraMoved()
    }

    /** `reresolve` is false on the POINTER look path: that capture-phase
     * look runs just before the same event reaches the tool's own
     * pointer-move, which resolves at the new camera AND the new cursor —
     * re-resolving here first would use the previous cursor position
     * (review finding) and do the work twice. The wheel look (latched) has
     * no pointer move behind it, so it keeps the re-resolve. */
    function flyLook(dxPx: number, dyPx: number, radPerPixel: number, reresolve = true): void {
      flySeedFromCamera()
      const { yawRad, pitchRad } = lookAroundDrag(flyYaw, flyPitch, dxPx, dyPx, radPerPixel)
      flyYaw = yawRad
      flyPitch = pitchRad
      flyApplyPose(currentEye(), reresolve)
    }

    function flyFrame(nowMs: number): void {
      flyRaf = null
      if (!flyEngaged()) return
      const dt = nowMs - flyLastFrameMs
      flyLastFrameMs = nowMs
      flySeedFromCamera()
      const d = flight.step(dt, flyYaw, flyPitch)
      if (d[0] !== 0 || d[1] !== 0 || d[2] !== 0) {
        const eye = currentEye()
        flyApplyPose([eye[0] + d[0], eye[1] + d[1], eye[2] + d[2]])
      }
      if (flight.isMoving) flyRaf = requestAnimationFrame(flyFrame)
    }
    /** The frame loop runs only while engaged AND moving (§3.4): started on
     * a key press, it stops itself once the glide rests. */
    function flyEnsureLoop(): void {
      if (flyRaf !== null || !flyEngaged()) return
      flyLastFrameMs = performance.now()
      flyRaf = requestAnimationFrame(flyFrame)
    }
    function flyStopLoop(): void {
      if (flyRaf !== null) {
        cancelAnimationFrame(flyRaf)
        flyRaf = null
      }
    }

    /** Flight along the view direction is invisible under parallel
     * (§3.5), so the first MOVEMENT key switches to perspective, and
     * nothing is restored on exit. Engaging alone (a bare right press, a
     * right-click, a look-only hold) never changes the projection. */
    function flyEnsurePerspective(): void {
      if (rig.projection === 'parallel') toggleProjection()
    }

    /** A flight begins (either engagement; idempotent): OrbitControls off,
     * pose seeded. The projection waits for a movement key
     * (`flyEnsurePerspective`). */
    function flyBegin(): void {
      if (viewTurn !== null) cancelCameraTween()
      controls.enabled = false
      flySeedFromCamera()
      flyLastFrameMs = performance.now()
    }

    /** The LAST engagement ends: keys and velocity reset, OrbitControls back
     * unless a walkthrough tool owns it, with its target re-seeded ahead of
     * the eye at the depth of whatever sits at the view center (so a
     * following middle-button orbit orbits around what's on screen — the
     * walkthrough exit's own reseed), falling back to the prior orbit
     * distance when nothing is there. `prior` is read BEFORE the target is
     * overwritten, for the same evaluation-order reason the walkthrough exit
     * documents. */
    function flyEnd(): void {
      flyStopLoop()
      flight.stop()
      flyLockClickPointerId = null
      if (!WALKTHROUGH_TOOL_NAMES.has(toolController.activeToolName)) {
        const prior = controls.getDistance()
        camera.getWorldDirection(walkthroughForwardV)
        const depth = pickDepthAlongRay(makeWorldRay(0, 0, camera))
        const dist = depth !== null && depth > controls.minDistance
          ? Math.min(depth, controls.maxDistance)
          : Math.min(controls.maxDistance, Math.max(controls.minDistance, prior))
        controls.target.copy(camera.position).addScaledVector(walkthroughForwardV, dist)
        controls.enabled = true
        stopInertia(controls)
        controls.update()
      }
      syncWalkthroughToolFromCamera()
      noteCameraMoved()
      recordCameraInput()
      scheduleRender()
    }

    function flyHoldBegin(ev: PointerEvent): void {
      if (flyHold || readOnlyRef.current) return
      flyHold = true
      flyPointerId = ev.pointerId
      flyPrevButtons = ev.buttons
      flyLookX = ev.clientX
      flyLookY = ev.clientY
      try {
        renderer.domElement.setPointerCapture(ev.pointerId)
      } catch {
        /* a pointer the browser no longer tracks — the hold still works on-canvas */
      }
      flyBegin()
      // The cursor hides where it is and comes back there on release.
      noteFlyScreenOffset(ev)
      cursorLock.request(ev.screenX, ev.screenY, { gesture: true })
      // Shift already down at the press sprints from the first frame (review
      // finding): no Shift keydown will arrive while engaged.
      flight.setSprint(ev.shiftKey)
      reportFly()
    }
    function flyHoldEnd(): void {
      if (!flyHold) return
      flyHold = false
      flyPointerId = null
      if (!flyLatched) {
        flyEnd()
        cursorLock.release()
      }
      reportFly()
    }
    function setFlyLatched(on: boolean): void {
      const want = on && !readOnlyRef.current
      if (want === flyLatched) return
      flyLatched = want
      if (want) {
        flyBegin()
        // Hidden at the view center (and back there on exit): the menu
        // click that latched the flight left the cursor over the menu,
        // where a frozen cursor would steer its events away from the view.
        const c = flyViewCenterScreen()
        cursorLock.request(c.x, c.y)
      } else if (!flyHold) {
        flyEnd()
        cursorLock.release()
      }
      reportFly()
    }

    function onFlyPointerDownCapture(ev: PointerEvent): void {
      if (ev.pointerType === 'touch') return
      if (ev.button === 2 && !rightPans()) {
        flyHoldBegin(ev)
        return
      }
      // A latched flight that lost its lock (a focus loss, a request denied
      // for want of a gesture): a left click on the view locks again, and
      // is the lock's — not a pick. Never where no lock can be had, where
      // the click is the tool's as always.
      if (ev.button === 0 && flyLatched && !cursorLock.locked && cursorLock.available) {
        ev.preventDefault()
        ev.stopImmediatePropagation()
        flyLockClickPointerId = ev.pointerId
        // Captured, so the release reaches this listener wherever the
        // cursor is by then (a warp, the window edge) and the id never
        // goes stale to swallow a later real release (review finding).
        try {
          renderer.domElement.setPointerCapture(ev.pointerId)
        } catch {
          /* a pointer the browser no longer tracks */
        }
        noteFlyScreenOffset(ev)
        const c = flyViewCenterScreen()
        cursorLock.request(c.x, c.y, { gesture: true })
      }
    }
    function onFlyPointerMoveCapture(ev: PointerEvent): void {
      if (ev.pointerType === 'touch') return
      if (!cursorLock.locked) noteFlyScreenOffset(ev)
      const prev = flyPrevButtons
      flyPrevButtons = ev.buttons
      const rightNow = (ev.buttons & 2) !== 0
      const rightWas = (prev & 2) !== 0
      // A chorded right press (another button was already down). With the
      // left button held it is Fly's whatever the setting says.
      if ((!rightPans() || (ev.buttons & 1) !== 0) && !flyHold && rightNow && !rightWas && ev.button === 2) {
        flyHoldBegin(ev)
        return
      }
      if (!flyHold) {
        // Latched with the cursor locked: the mouse (or a trackpad finger)
        // looks with no button held.
        if (flyLatched && cursorLock.locked) {
          const { dx, dy } = flyLookDelta(true, ev, { x: 0, y: 0 })
          if (dx !== 0 || dy !== 0) flyLook(dx, dy, LOOK_AROUND_RAD_PER_PIXEL, false)
        }
        return
      }
      if (ev.pointerId !== flyPointerId) return
      // A chorded right release (another button is still down).
      if (rightWas && !rightNow) {
        flyHoldEnd()
        return
      }
      // A chorded LEFT press/release: replay it into the tool path.
      const leftNow = (ev.buttons & 1) !== 0
      const leftWas = (prev & 1) !== 0
      if (ev.button === 0 && leftNow !== leftWas) {
        const synth = new PointerEvent(leftNow ? 'pointerdown' : 'pointerup', {
          clientX: ev.clientX,
          clientY: ev.clientY,
          screenX: ev.screenX,
          screenY: ev.screenY,
          button: 0,
          buttons: ev.buttons,
          pointerId: ev.pointerId,
          pointerType: ev.pointerType,
          isPrimary: ev.isPrimary,
          shiftKey: ev.shiftKey,
          ctrlKey: ev.ctrlKey,
          metaKey: ev.metaKey,
          altKey: ev.altKey,
          detail: 1,
          bubbles: false,
        })
        if (leftNow) onPointerDownTracked(synth)
        else onPointerUpTracked(synth)
      }
      // Mouse-look (§3.2): raw movement while the cursor is locked (its
      // position is frozen), else incremental deltas since the last sample;
      // the Look Around sensitivity either way, pitch clamp in
      // `lookAroundDrag`.
      const { dx, dy } = flyLookDelta(cursorLock.locked, ev, { x: flyLookX, y: flyLookY })
      flyLookX = ev.clientX
      flyLookY = ev.clientY
      if (dx !== 0 || dy !== 0) flyLook(dx, dy, LOOK_AROUND_RAD_PER_PIXEL, false)
      // A tool's own chorded click can't drop the capture (implicit release
      // happens only on the LAST button's pointerup), but keep the hold
      // tracking off-canvas regardless of who else touched capture.
      if (!renderer.domElement.hasPointerCapture(ev.pointerId)) {
        try {
          renderer.domElement.setPointerCapture(ev.pointerId)
        } catch {
          /* see flyHoldBegin */
        }
      }
    }
    function onFlyPointerUpCapture(ev: PointerEvent): void {
      if (ev.pointerId === flyLockClickPointerId) {
        flyLockClickPointerId = null
        if (ev.button === 0) {
          ev.preventDefault()
          ev.stopImmediatePropagation()
          return
        }
      }
      if (!flyHold || ev.pointerId !== flyPointerId) return
      flyPrevButtons = ev.buttons
      if (ev.type === 'pointercancel' || ev.button === 2 || (ev.buttons & 2) === 0) flyHoldEnd()
    }
    function onFlyLostCapture(ev: PointerEvent): void {
      // Not while locked: acquiring the Pointer Lock releases pointer
      // capture, and a locked pointer's events reach the element anyway.
      if (flyHold && ev.pointerId === flyPointerId && !cursorLock.locked) flyHoldEnd()
    }
    function onFlyWheelCapture(ev: WheelEvent): void {
      if (!flyEngaged()) return
      // Ours entirely: no dolly, no fov, no pivot retarget behind it.
      ev.preventDefault()
      ev.stopImmediatePropagation()
      // Shift sprints, and may be down for either reading below.
      const { deltaX, deltaY } = wheelDeltas(ev)
      if (flyHold || ev.ctrlKey || cursorLock.locked) {
        // Speed (§3.3): the wheel while the button is held, or whenever
        // the cursor is locked (the mouse or finger looks, so the wheel
        // and a two-finger scroll are free to be the speed); a pinch while
        // latched, which Chromium and Firefox deliver as ctrl+wheel (WebKit
        // delivers it as gesture events — `onFlyGesture` below). Session-
        // persistent in `flight`.
        flight.wheel(deltaY, ev.deltaMode)
        reportFly()
        return
      }
      // Latched, no lock to be had (§10): a two-finger scroll looks around.
      // Scrolling "down" (`deltaY > 0`, content moving up) pitches down and
      // scrolling right yaws right — the same reading of the deltas on both
      // natural and classic scroll directions.
      const scale = ev.deltaMode === 1 ? 16 : ev.deltaMode === 2 ? 800 : 1
      flyLook(deltaX * scale, deltaY * scale, LOOK_AROUND_RAD_PER_PIXEL * FLY_SCROLL_LOOK_GAIN)
    }
    // WebKit (the macOS desktop shell's WKWebView, Safari) reports a trackpad
    // pinch as its own gesturestart/gesturechange/gestureend events carrying
    // a cumulative `scale`, never as ctrl+wheel (review finding) — the
    // latched flight's speed pinch would otherwise be dead on the primary
    // laptop target. Non-standard, so the events are typed structurally.
    let flyGestureScale = 1
    function onFlyGesture(ev: Event): void {
      if (!flyEngaged()) return
      ev.preventDefault()
      const scale = (ev as Event & { scale?: number }).scale
      if (ev.type === 'gesturestart' || typeof scale !== 'number' || !(scale > 0)) {
        flyGestureScale = 1
        return
      }
      if (ev.type === 'gesturechange') {
        flight.scaleSpeed(scale / flyGestureScale)
        flyGestureScale = scale
        reportFly()
      }
    }
    function flyKeyBelongsElsewhere(ev: KeyboardEvent): boolean {
      const t = ev.target as HTMLElement | null
      if (t !== null && (t.tagName === 'INPUT' || t.tagName === 'TEXTAREA' || t.isContentEditable)) return true
      // A tool mid-measurement-entry owns the keyboard (§3.6) — "45deg" has
      // a d and an e in it. The same per-key reading `ViewportApi.
      // isCapturingInput` gives App's shortcut gates (declared in the api
      // block, out of scope here).
      if (fovEntryBuffer !== null) return true
      const tool = toolController.activeTool
      if ('capturesKey' in tool) {
        const key = translateTypedKey(ev, effectiveDecimalMark(), tool as LockedTool)
        return (tool as { capturesKey(key: string): boolean }).capturesKey(key)
      }
      return 'capturingInput' in tool && (tool as { capturingInput(): boolean }).capturingInput()
    }
    function onFlyKeyDownCapture(ev: KeyboardEvent): void {
      if (isViewerEvent(ev) || settingsPageOpen()) return
      if (!flyEngaged()) return
      if (ev.metaKey || ev.ctrlKey || ev.altKey) return
      if (flyKeyBelongsElsewhere(ev)) return
      if (ev.key === 'Escape') {
        if (!flyLatched) return
        ev.preventDefault()
        ev.stopPropagation()
        setFlyLatched(false)
        return
      }
      if (ev.key === 'Shift') {
        ev.preventDefault()
        ev.stopPropagation()
        flight.setSprint(true)
        flyEnsureLoop()
        return
      }
      const key = flyKeyForCode(ev.code)
      if (key === null) return
      ev.preventDefault()
      ev.stopPropagation()
      // Auto-repeats press too: `press` is a Set add, and a key physically
      // held before engagement (or across a blur) is only ever seen as a
      // repeat (review finding).
      flyEnsurePerspective()
      flight.press(key)
      flyEnsureLoop()
    }
    function onFlyKeyUpCapture(ev: KeyboardEvent): void {
      // macOS sends no keyup for a letter released while Command is down.
      if (ev.key === 'Meta') flight.clearKeys()
      if (ev.key === 'Shift') flight.setSprint(false)
      const key = flyKeyForCode(ev.code)
      if (key !== null) flight.release(key)
    }
    function onWindowBlurClearsFly(): void {
      // A blur swallows both the keyup and the pointerup (Cmd-Tab mid-hold).
      flight.stop()
      if (flyHold) flyHoldEnd()
      // A latched flight stays on but gives the cursor back: the other
      // app needs it. A click on the view locks again.
      cursorLock.release()
      reportFly()
    }
    /** A text field taking focus while latched (the palette, a dialog
     * opened by shortcut) gets the cursor back too — it is unclickable
     * frozen and hidden (review finding). The flight stays on; a click on
     * the view locks again. */
    function onFocusInReleasesFlyLock(ev: FocusEvent): void {
      if (!flyLatched || flyHold) return
      const t = ev.target as HTMLElement | null
      if (t === null || !(t.tagName === 'INPUT' || t.tagName === 'TEXTAREA' || t.isContentEditable)) return
      cursorLock.release()
      reportFly()
    }
    el.addEventListener('pointerdown', onFlyPointerDownCapture, true)
    el.addEventListener('pointermove', onFlyPointerMoveCapture, true)
    el.addEventListener('pointerup', onFlyPointerUpCapture, true)
    el.addEventListener('pointercancel', onFlyPointerUpCapture, true)
    renderer.domElement.addEventListener('lostpointercapture', onFlyLostCapture)
    // Registered BEFORE the fov/retarget wheel captures below so its
    // stopImmediatePropagation reaches them (same-element capture listeners
    // fire in registration order).
    el.addEventListener('wheel', onFlyWheelCapture, { capture: true, passive: false })
    for (const type of ['gesturestart', 'gesturechange', 'gestureend']) {
      el.addEventListener(type, onFlyGesture, { capture: true, passive: false })
    }
    window.addEventListener('keydown', onFlyKeyDownCapture, true)
    window.addEventListener('keyup', onFlyKeyUpCapture, true)
    window.addEventListener('blur', onWindowBlurClearsFly)
    document.addEventListener('focusin', onFocusInReleasesFlyLock)

    // Shift-fov drag/wheel pre-emption (camera-playtest2.md §3): CAPTURE
    // phase on `el` (the canvas's PARENT, not the canvas itself — see
    // onFovDragPointerDownCapture's doc for why registering on the canvas
    // wouldn't run early enough to beat OrbitControls' own listener).
    el.addEventListener('pointerdown', onFovDragPointerDownCapture, true)
    el.addEventListener('wheel', onFovWheelCapture, { capture: true, passive: false })
    // Pivot-at-cursor-depth (cameraDepth.ts): capture phase so these run
    // BEFORE OrbitControls' own wheel/pointerdown handlers on the canvas.
    el.addEventListener('wheel', onScrollNavigationWheelCapture, { capture: true, passive: false })
    el.addEventListener('wheel', onRetargetWheelCapture, { capture: true, passive: true })
    el.addEventListener('pointerdown', onRetargetPointerDownCapture, { capture: true })
    // A real pointer-capture loss (unrelated to our own release/abort
    // paths, e.g. the OS reclaiming capture) — abort exactly like Escape,
    // scoped to the arming pointer (findings 1+2, camera-playtest2 DELTA
    // review): `lostpointercapture` fires per-pointer, and OrbitControls
    // itself calls `setPointerCapture` on OTHER pointers for its own
    // gestures (e.g. a second touch mid pinch-zoom) — that pointer's own
    // capture loss must not end a drag it never armed.
    const onFovDragLostPointerCapture = (ev: PointerEvent) => abortFovDrag(ev.pointerId)
    renderer.domElement.addEventListener('lostpointercapture', onFovDragLostPointerCapture)
    // Cmd-Tab / devtools / another window — the button may still be
    // physically held with no further event ever reaching us. Unlike the
    // listeners above, a window blur has no pointer of its own to scope
    // to and genuinely should end the drag regardless of which pointer
    // armed it — the omitted argument gets the unconditional abort.
    const onFovDragWindowBlur = () => abortFovDrag()
    window.addEventListener('blur', onFovDragWindowBlur)

    // ------------------------------------------------------- navigation devices
    // A 3D mouse, or any device that reports through input/navigationDevice.ts,
    // moves the view while it is deflected. deviceNavigator.ts has the frame
    // loop and the pivot, navigationMarks.ts what shows meanwhile; here is the
    // camera they move. Settings ▸ 3D Mouse is read on every frame. A device's
    // buttons run the commands bound to them in App.tsx.
    const navigationMarks = createNavigationMarks(el, {
      theme: () => currentTheme,
      shown: () => {
        const { showPivot, showCrosshair } = getSpaceMouseSettings()
        return { pivot: showPivot, crosshair: showCrosshair }
      },
      // At the pivot's depth along the view, as a point on the view axis.
      worldPerPixelAt: (point) => {
        const depth = point.clone().sub(camera.position).dot(camera.getWorldDirection(new THREE.Vector3()))
        return rig.worldPerPixel(Math.max(depth, 1e-6), Math.max(el.clientHeight, 1))
      },
    })
    threeScene.add(navigationMarks.group)
    navigationMarksGroup = navigationMarks.group
    /**
     * The face at the middle of the screen, if any, with the look-at point
     * moved down the view axis to its depth (nothing on screen moves; pan and
     * zoom then pace themselves on that surface). The background, the ground
     * and a sketch are no face.
     */
    function aimAtCenterFace(): DeviceV3 | null {
      const ray = makeWorldRay(0, 0, camera)
      const face = wasmScene.pick_face_geometry(
        ray.origin[0], ray.origin[1], ray.origin[2],
        ray.direction[0], ray.direction[1], ray.direction[2],
      )
      if (face === undefined) return null
      let depth: number
      try {
        depth = face.depth()
      } finally {
        face.free()
      }
      const hit: DeviceV3 = [
        ray.origin[0] + ray.direction[0] * depth,
        ray.origin[1] + ray.direction[1] * depth,
        ray.origin[2] + ray.direction[2] * depth,
      ]
      const target = targetAtDepth(currentEye(), currentForward(), hit, controls.minDistance)
      if (target === null) return null
      controls.target.set(target[0], target[1], target[2])
      // As for a wheel zoom: a surface beyond the dolly limit widens it, or
      // the next update would pull the eye toward the new target.
      admitViewDistance(controls.getDistance())
      return hit
    }
    /** Walk, Look Around and Position Camera pose the camera without OrbitControls. */
    const walkthroughTool = (): boolean => WALKTHROUGH_TOOL_NAMES.has(toolController.activeToolName)
    deviceNavigator = createDeviceNavigator({
      // Only the focused window's view moves, and not behind Settings, the
      // welcome screen or a dialog; a flight has the camera to itself.
      free: () => document.hasFocus() && !settingsPageOpen() && !dialogOwnsKeyboard() && !flyEngaged(),
      staysLevel: walkthroughTool,
      begin: () => {
        cancelCameraTween()
        settleCameraInput()
      },
      aimAtCenter: () => {
        aimTargetAlongView()
        return aimAtCenterFace()
      },
      read: (level) => {
        cancelCameraTween()
        aimTargetAlongView()
        // As when an orbit with the mouse starts: a roll is taken out, and a
        // plan view keeps its heading.
        if (level) levelOrbitAxis(controls, POLE_TILT)
        const right = new THREE.Vector3(1, 0, 0).applyQuaternion(camera.quaternion)
        return {
          eye: [camera.position.x, camera.position.y, camera.position.z],
          target: [controls.target.x, controls.target.y, controls.target.z],
          scale: rig.heightAtTarget(controls.getDistance()),
          parallel: rig.projection === 'parallel',
          up: [camera.up.x, camera.up.y, camera.up.z],
          right: [right.x, right.y, right.z],
        }
      },
      apply: (step) => {
        controls.target.set(...step.target)
        camera.position.set(...step.eye)
        camera.up.set(...step.up)
        camera.lookAt(controls.target)
        if (rig.projection === 'parallel' && step.zoomFactor !== 1) {
          // Within the wheel's own limits.
          const { zoom } = rig.orthographic
          const next = Math.min(Math.max(zoom / step.zoomFactor, controls.minZoom), controls.maxZoom)
          rig.scaleOrthoFrustum(zoom / next)
        }
        camera.updateProjectionMatrix()
        rig.syncInactiveCamera(controls.target)
        syncWalkthroughToolFromCamera()
        scheduleRender()
        recordCameraInput()
        noteCameraMoved()
        if (!leavesSnapToSettle()) reresolveToolAtPointer()
      },
      showPivot: (pivot) => {
        navigationMarks.show(pivot)
        scheduleRender()
      },
    }, () => {
      const settings = getSpaceMouseSettings()
      return { lockHorizon: settings.lockHorizon, shape: (m) => shapeMotion(m, settings) }
    })
    /** A walkthrough tool poses the camera and leaves `controls.target`
     * behind: put it back on the view axis, at the distance it was. */
    function aimTargetAlongView(): void {
      if (controls.enabled) return
      const distance = controls.getDistance()
      controls.target.copy(camera.position).addScaledVector(camera.getWorldDirection(new THREE.Vector3()), distance)
    }
    const unsubscribeDeviceMotion = onDeviceMotion((m) => deviceNavigator?.motion(m))
    const refreshNavigationMarks = (): void => {
      navigationMarks.refresh()
      scheduleRender()
    }
    const unsubscribeSpaceSettings = subscribeSpaceMouseSettings(refreshNavigationMarks)
    const unsubscribeSpaceTheme = subscribeTheme(refreshNavigationMarks)

    // ------------------------------------------------------------------ resize
    const resizeObserver = new ResizeObserver(() => {
      const w = el.clientWidth
      const h = el.clientHeight
      rig.setAspect(w / h)
      renderer.setSize(w, h)
      updateAxisResolution(originAxes, w, h)
      if (partAxesGroup !== null) setPartAxesResolution(partAxesGroup, w, h)
      // Keep every fat line (sketch edges, tool-preview rubber-bands) sized
      // to the new canvas — resize is the only time the resolution uniform
      // actually changes (the registry replaces the old per-frame traverse).
      updateFatLineResolutions(w, h)
      scheduleRender()
    })
    resizeObserver.observe(el)

    let wasBusy = getBusy() !== null
    const unsubscribeBusyStore = subscribeBusy(() => {
      const busy = getBusy() !== null
      if (busy && !wasBusy) {
        clearHostBuffer()
        cancelForBusy()
      }
      wasBusy = busy
      syncWaitCursor()
    })
    syncWaitCursor()

    // ------------------------------------------------------------------ cleanup
    return () => {
      unsubscribeBusyStore()
      el.classList.remove('viewport-busy')
      unsubscribeDeviceMotion()
      unsubscribeSpaceSettings()
      unsubscribeSpaceTheme()
      deviceNavigator?.dispose()
      navigationMarks.dispose()
      unsubscribeCopiesLinked()
      setDraftSolidSelector(null)
      renderScheduler.cancel()
      document.removeEventListener('visibilitychange', onVisibilityChange)
      // A Scene camera tween and its settle timer outlive nothing: cancel
      // both so no post-unmount frame or callback fires into a torn-down
      // tree (docs/design/scenes.md §5).
      cancelCameraTween()
      if (cameraSettledTimer !== null) {
        clearTimeout(cameraSettledTimer)
        cameraSettledTimer = null
      }
      controls.removeEventListener('change', scheduleRender)
      controls.removeEventListener('change', recordCameraInput)
      controls.removeEventListener('change', noteCameraMoved)
      controls.removeEventListener('change', reresolveToolDuringCameraDrag)
      controls.removeEventListener('start', onControlsStart)
      controls.removeEventListener('start', cancelCameraTween)
      controls.removeEventListener('end', onControlsEnd)
      window.removeEventListener('pointerdown', onCameraPointerDown, true)
      window.removeEventListener('pointerup', onCameraPointerUp, true)
      window.removeEventListener('pointercancel', onCameraPointerUp, true)
      // Don't leave the parent thinking a drag is still active mid-teardown.
      if (cameraDragActive) onCameraDragChangeRef.current?.(false)
      document.removeEventListener('focusin', onHostBufferFocusIn)
      window.removeEventListener('blur', clearHostBuffer)
      window.removeEventListener('keydown', noteModifierDuringBusy, true)
      window.removeEventListener('keydown', onShiftKeyDown)
      window.removeEventListener('keyup', onShiftKeyUp)
      window.removeEventListener('keydown', onPreciseModifierKeyDown)
      window.removeEventListener('keyup', onPreciseModifierKeyUp)
      window.removeEventListener('blur', onWindowBlurClearsPreciseOrbit)
      renderer.domElement.removeEventListener('pointerdown', onOrbitPressForceBase)
      window.removeEventListener('blur', onWindowBlurClearsShiftLock)
      window.removeEventListener('keydown', onCtrlKeyDown, true)
      window.removeEventListener('keyup', onCtrlKeyUp)
      window.removeEventListener('keydown', onModeModifierKeyDown)
      window.removeEventListener('keyup', onModeModifierKeyUp)
      window.removeEventListener('blur', onWindowBlurClearsModeModifierTap)
      window.removeEventListener('wheel', onWheelClearsModifierTaps, true)
      window.removeEventListener('keydown', onGuideSuppressKeyDown)
      window.removeEventListener('keyup', onGuideSuppressKeyUp)
      window.removeEventListener('blur', onWindowBlurClearsGuideSuppress)
      window.removeEventListener('keydown', onAltKeyDown)
      window.removeEventListener('keyup', onAltKeyUp)
      window.removeEventListener('keydown', onRegisteredToolKeyDown)
      window.removeEventListener('keyup', onRegisteredToolKeyUp)
      window.removeEventListener('blur', onWindowBlurClearsEyedropper)
      window.removeEventListener('keydown', onPrecisionKey)
      window.removeEventListener('keyup', onPrecisionKey)
      window.removeEventListener('blur', onWindowBlurClearsPrecision)
      flyStopLoop()
      if (flyLockLossTimer !== null) {
        clearTimeout(flyLockLossTimer)
        flyLockLossTimer = null
      }
      cursorLock.detach()
      el.removeEventListener('pointerdown', onFlyPointerDownCapture, true)
      el.removeEventListener('pointermove', onFlyPointerMoveCapture, true)
      el.removeEventListener('pointerup', onFlyPointerUpCapture, true)
      el.removeEventListener('pointercancel', onFlyPointerUpCapture, true)
      renderer.domElement.removeEventListener('lostpointercapture', onFlyLostCapture)
      el.removeEventListener('wheel', onFlyWheelCapture, { capture: true })
      for (const type of ['gesturestart', 'gesturechange', 'gestureend']) {
        el.removeEventListener(type, onFlyGesture, { capture: true })
      }
      window.removeEventListener('keydown', onFlyKeyDownCapture, true)
      window.removeEventListener('keyup', onFlyKeyUpCapture, true)
      window.removeEventListener('blur', onWindowBlurClearsFly)
      document.removeEventListener('focusin', onFocusInReleasesFlyLock)
      window.removeEventListener('blur', onWindowBlurClearsLoupe)
      clearLoupeTimer()
      window.removeEventListener('keydown', onKeyDownRecord)
      window.removeEventListener('keyup', onKeyUpRecord)
      renderer.domElement.removeEventListener('webglcontextlost', onContextLost)
      renderer.domElement.removeEventListener('webglcontextrestored', onContextRestored)
      contextLostOverlay?.remove()
      softwareNotice?.remove()
      renderer.domElement.removeEventListener('contextmenu', onContextMenu)
      renderer.domElement.removeEventListener('pointermove', onPointerMoveTracked)
      renderer.domElement.removeEventListener('pointerenter', onCanvasPointerEnter)
      renderer.domElement.removeEventListener('pointerleave', onCanvasPointerLeave)
      renderer.domElement.removeEventListener('pointerdown', onPointerDownTracked)
      renderer.domElement.removeEventListener('pointerup', onPointerUpTracked)
      renderer.domElement.removeEventListener('pointercancel', onPointerCancel)
      window.removeEventListener('blur', onWindowBlurMarquee)
      renderer.domElement.removeEventListener('dblclick', onDoubleClickTracked)
      marqueeOverlay.remove()
      loupeOverlay.remove()
      window.removeEventListener('keydown', onKeyDownTracked)
      el.removeEventListener('pointerdown', onFovDragPointerDownCapture, true)
      el.removeEventListener('wheel', onFovWheelCapture, true)
      el.removeEventListener('wheel', onScrollNavigationWheelCapture, true)
      scrollGesture.finish()
      el.removeEventListener('wheel', onRetargetWheelCapture, true)
      el.removeEventListener('pointerdown', onRetargetPointerDownCapture, true)
      renderer.domElement.removeEventListener('lostpointercapture', onFovDragLostPointerCapture)
      window.removeEventListener('blur', onFovDragWindowBlur)
      resizeObserver.disconnect()
      unsubscribeTheme()
      themeUnsubscribed = true
      unsubscribeZoomWheelSpeed()
      unsubscribeSmoothCamera()
      unsubscribeRightButtonPan()
      unsubscribeToolPointer()
      unsubscribeLengthUnit()
      unsubscribeDecimalMark()
      disposeOriginAxes(originAxes)
      if (partAxesGroup !== null) disposePartAxes(partAxesGroup)
      rebuildPartAxesRef.current = () => { /* unmounted */ }
      infiniteGrid.dispose()
      shopGradientTexture?.dispose()
      controls.dispose()
      mutationReplayDisposed = true
      referenceEdge.clear()
      cueLayer.clear()
      drawPlaneCueLayer.clear()
      faceCueLayer.clear()
      siblingPreview.end()
      sceneRenderer.dispose()
      toolControllerRef.current = null
      switchToolRef.current = null
      sceneRendererRef.current = null
      drawPlaneCueLayerRef.current = null
      faceCueLayerRef.current = null
      updateFaceCueRef.current = null
      queueMutationReplayRef.current = null
      if (customPipExpiryTimer !== null) clearTimeout(customPipExpiryTimer)
      if (apiRefRef.current !== undefined) {
        apiRefRef.current.current = null
      }
      reflectionEnvironment.dispose()
      renderer.dispose()
      el.removeChild(renderer.domElement)
      el.style.position = ''
    }
  // wasmScene is stable for the lifetime of the app; no re-init on each change
  // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [wasmScene])

  // React to activeTool changes from parent without re-mounting the effect.
  //
  // MUST be a layout effect, not a passive one: switchToolRef.current arms
  // the pointer-handling state a tool activation depends on (Zoom Window's
  // `zoomWindowActive`, camera tools' `cameraModeRef`/`mouseButtons.LEFT`,
  // walkthrough tools' `controls.enabled`, …). A passive `useEffect` is
  // flushed on a LATER macrotask, after the browser has already had a
  // chance to paint — so a menu click that sets `activeTool` can be
  // followed by a real pointerdown (a fast click-drag straight from the
  // Camera menu onto the canvas) BEFORE that effect ever runs. That
  // pointerdown then sees the OLD arm-state and gets routed to whatever
  // the PREVIOUS tool was (typically Select's marquee), silently
  // swallowing the gesture — this was the "Zoom Window ignores the first
  // drag" defect: the drag wasn't lost, it was misrouted, and the very
  // next drag "worked" only because by then the effect had long since
  // flushed. `useLayoutEffect` runs synchronously right after the commit,
  // before the browser can paint or dispatch another input event, so the
  // arm-state is always current by the time any subsequent pointer event
  // can possibly arrive.
  useLayoutEffect(() => {
    if (activeToolProp !== undefined && switchToolRef.current !== null) {
      // Last-applied guard (see `shouldSkipToolSwitch`'s and
      // `lastAppliedToolNameRef`'s doc comments): this effect re-runs both
      // for genuine parent-driven switches AND for the ECHO of an internal
      // transition Viewport itself just reported via `onInternalToolChange`
      // (Position Camera's auto-handoff to Look Around, Escape-to-Select,
      // …) — by the time that echo lands here the tool controller has
      // already made the switch, so re-invoking `switchToolRef` would
      // re-run the whole switch body a second time for a transition that
      // already happened (double-applying the walkthrough-exit reseed,
      // tearing down and replacing the tool instance the first invocation
      // just created). Compare against `lastAppliedToolNameRef`, NOT
      // `toolController.activeToolName` — several switch-body branches
      // (Orbit/Pan/Zoom/Zoom Window/default) call `resetToSelect()`, so the
      // controller's name is 'Select' while one of those is active and
      // would wrongly match (and skip) an unrelated later switch TO
      // 'Select'. Skip only when the requested name is already the last one
      // actually applied AND nothing forced a reapply — an explicit
      // reselect of an already-active camera tool still bumps
      // `activeToolSeqProp` (App.tsx `toolActivationSeq`) and must still go
      // through.
      const seqChanged = activeToolSeqProp !== lastAppliedToolSeqRef.current
      if (!shouldSkipToolSwitch(activeToolProp, lastAppliedToolNameRef.current, seqChanged)) {
        switchToolRef.current(activeToolProp)
      }
    }
    lastAppliedToolSeqRef.current = activeToolSeqProp
    // `activeToolSeqProp` is intentionally not read above (beyond the guard)
    // — it exists only to force this effect to re-run when the parent
    // explicitly reselects an unchanged `activeToolProp` (see the prop's
    // doc comment).
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [activeToolProp, activeToolSeqProp])

  // Reflect the editing context path into the renderer (isolation fade) and the
  // active tool (scoped editing) when the parent changes it.
  useEffect(() => {
    activeContextRef.current = activeContext
    const editContext = computeEditContext(wasmSceneRef.current, activeContext)
    wasmSceneRef.current.set_active_inference_instance(
      editContext.kind === 'instance' ? editContext.id : undefined,
    )
    // Compute the lit-instance set for isolation from the WHOLE context
    // chain (component-edit-parity.md Finding 2, plus the delta-review
    // Finding 2/3 fixes on top of it) — member ids alone (`activeLitSet`)
    // can't tell one instance's placement apart from a sibling instance of
    // the SAME definition, since they share the exact same member geometry,
    // and a group context must light its own member instances too. See
    // `computeLitInstances` for the full rationale.
    const litInstances = computeLitInstances(wasmSceneRef.current, activeContext)
    // While a session is open with NO object context pushed on top of it,
    // the session owns the renderer's isolation fade
    // (`refreshSessionScope`): this effect can refire while a session is
    // open even though `activeContext` is (still) empty — App's
    // session-open state churn is enough to hand `activeContext` a fresh
    // (still empty) identity — and re-asserting `activeLitSet ?? null` here
    // clobbered the session's scope back to "nothing dimmed" (verified in a
    // real-browser trace). Re-assert the session's own scope in that case
    // instead, so the two writers agree instead of racing. An object
    // context CAN sit on top of a session now (design: object pushes are
    // allowed while a session is open) — once one is pushed, drilling in
    // narrows scope further, so the ordinary K1/K2 lit sets win instead
    // (matching pre-session behavior exactly at that depth).
    const inSession = activeContext.length === 0
    const objectLit = inSession ? explodeSessionObjectIdsRef.current ?? activeLitSet ?? null : activeLitSet ?? null
    const instanceLit = inSession ? sessionInstanceIdsRef.current ?? litInstances : litInstances
    // Frame free sketches are in scope only for the session itself; an
    // object or legacy-instance context (even atop a session) excludes them.
    pushActiveScope(sceneRendererRef.current, wasmSceneRef.current, objectLit, instanceLit, inSession)
    const tool = toolControllerRef.current?.activeTool
    if (tool !== undefined) {
      // The single editing-context channel (component-edit-parity.md phase
      // A1) — replaces the four separate id/boolean channels this effect
      // used to compute by hand (`setActiveContext`/`setComponentContext`/
      // `setContextScoped`/`setActiveGroup`).
      applyEditContext(tool, editContext)
    }
    // A drawing-plane cue rendered for the OUTGOING context no longer
    // applies (e.g. a tool's non-ground plane cue from before entering/
    // exiting an object) — don't wait for the next pointer move to hide it
    // (Blocker 3, mirrors the tool-switch clear above).
    drawPlaneCueLayerRef.current?.clear()
    faceCueLayerRef.current?.clear()
    updateHideRestRef.current?.()
    // The parked pointer's cue must follow the new pick scope now, not on the
    // next move: the same deferred, gated replay a mutation gets.
    queueMutationReplayRef.current?.()
    scheduleRenderRef.current()
  }, [activeContext, activeLitSet])

  // Reflect the parent's selection into the renderer highlight (e.g. a click in
  // the tree). Object and instance refs are passed straight through; group
  // refs own no geometry themselves, so they're expanded (recursively —
  // groups nest) to their leaf objects/instances via the shared
  // `collectLeafIds` helper before being handed to setSelected/
  // setSelectedInstances.
  // Push the latest material id into a live PaintTool without re-creating it.
  useEffect(() => {
    currentMaterialIdRef.current = currentMaterialId
    const tool = toolControllerRef.current?.activeTool
    if (tool instanceof PaintTool) {
      tool.setCurrentMaterial(currentMaterialId)
    }
  }, [currentMaterialId])

  useEffect(() => {
    selectedIdsRef.current = selectedIds
    // Push the live selection into the active tool (Tool.setSelection):
    // tools that snapshot the selection at creation (Move/Rotate/Scale)
    // must not keep committing against handles an undo/redo has since
    // killed — the app-level prune flows through here like any other
    // selection change.
    const activeToolForSelection = toolControllerRef.current?.activeTool
    if (activeToolForSelection !== undefined && 'setSelection' in activeToolForSelection) {
      (activeToolForSelection as { setSelection(nodes: NodeRef[]): void }).setSelection([...selectedIds])
      // A hint that depends on the selection ("Select what to copy first.")
      // must follow it without waiting for the next pointer event.
      reportToolHintRef.current?.()
    }
    // Collect leaf object ids, instance ids, and sketch ids for highlighting
    // (`highlightSetsFor`, shared with the transform tools' hover highlight).
    // Groups recurse via group_members so a group selection (e.g. an
    // imported component's outermost group) highlights every leaf object and
    // instance it contains, however deeply nested.
    const sets = highlightSetsFor(selectedIds, highlightDeps(wasmSceneRef.current))
    const activeInstance = activeInstanceOf(activeContext)
    sceneRendererRef.current?.setSelected(activeInstance === null ? sets.objects : [])
    sceneRendererRef.current?.setSelectedInstances(sets.instances)
    sceneRendererRef.current?.setSelectedInstanceMembers(
      activeInstance,
      activeInstance === null ? [] : sets.objects,
    )
    sceneRendererRef.current?.setSelectedSketches(sets.sketches)
    sceneRendererRef.current?.setSelectedDraft(sets.draftSegments)
    sceneRendererRef.current?.setSelectedSketchInstance(
      activeInstance,
    )
    // A selected node outside the context shows while it is selected.
    updateHideRestRef.current?.()
    rebuildPartAxesRef.current()
    // A selection now present ends the transform tools' hover; one cleared
    // brings it back under a resting cursor.
    refreshAcquireHoverRef.current?.()
    scheduleRenderRef.current()
  }, [selectedIds, activeContext])

  useEffect(() => {
    hideRestRef.current = hideRestOfModel
    updateHideRestRef.current?.()
  }, [hideRestOfModel])

  // Reflect the guide target into the active tool (Move's guide target,
  // like Tool.setSelection).
  useEffect(() => {
    selectedGuideRef.current = guideTarget
    const activeTool = toolControllerRef.current?.activeTool
    if (activeTool !== undefined && 'setGuideTarget' in activeTool) {
      (activeTool as { setGuideTarget(guide: bigint | null): void }).setGuideTarget(guideTarget)
      reportToolHintRef.current?.()
    }
    refreshAcquireHoverRef.current?.()
    scheduleRenderRef.current()
  }, [guideTarget])

  // Reflect the carried guides into the active tool, as the guide target.
  useEffect(() => {
    carriedGuidesRef.current = guidesCarried
    const activeTool = toolControllerRef.current?.activeTool
    if (activeTool !== undefined && 'setCarriedGuides' in activeTool) {
      (activeTool as { setCarriedGuides(guides: readonly bigint[]): void }).setCarriedGuides(guidesCarried)
      reportToolHintRef.current?.()
    }
    refreshAcquireHoverRef.current?.()
    scheduleRenderRef.current()
  }, [guidesCarried])

  // Reflect the selected construction guides into the renderer highlight,
  // and into the active tool that carries them all (Scale, Flip).
  useEffect(() => {
    sceneRendererRef.current?.setSelectedGuides(selectedGuides)
    const activeTool = toolControllerRef.current?.activeTool
    if (activeTool !== undefined && 'setSelectedGuides' in activeTool) {
      (activeTool as { setSelectedGuides(guides: readonly bigint[]): void }).setSelectedGuides(selectedGuides)
      reportToolHintRef.current?.()
    }
    scheduleRenderRef.current()
  }, [selectedGuides])

  // Reflect the selected annotations into the renderer highlight
  // (docs/design/dimensions-text.md).
  useEffect(() => {
    sceneRendererRef.current?.setSelectedAnnotations(selectedAnnotations)
    scheduleRenderRef.current()
  }, [selectedAnnotations])

  return (
    <div
      ref={containerRef}
      style={{ width: '100%', height: '100%' }}
    />
  )
}
