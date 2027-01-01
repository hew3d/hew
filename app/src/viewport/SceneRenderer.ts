/**
 * SceneRenderer — manages THREE.js meshes for live scene geometry.
 *
 * After any committed kernel mutation, call `refresh()` to:
 *   1. Pull object_ids() and object_mesh(id) for each object
 *   2. Rebuild the viewport meshes (flat-shaded faces + edge LineSegments)
 *   3. Dispose old GPU buffers
 *
 * Component placements draw as GPU-instanced batches: one THREE.InstancedMesh
 * (+ one instanced edge LineSegments) per (definition member, side bucket), so
 * draw calls scale with distinct members × material groups instead of with
 * placements. Per-instance state (selection color, isolation lighting,
 * transform preview) is handled by MATERIALIZING the affected placement out of
 * its batch into the classic per-instance Group path — see `_syncMaterialized`.
 *
 * A definition's members can themselves be instances/groups (nested
 * components): each instance's `instance_expanded_members`/
 * `instance_expanded_local_poses` give the fully EXPANDED leaf-object
 * placements — nested member instances composed, member groups descended —
 * with a def-local pose per placement (identity for a flat definition, so
 * every code path below is pixel-identical to before nesting existed). A
 * leaf member can appear more than once per instance (a nested definition
 * placing the same leaf N times), so one instance can own several batch
 * slots for the SAME member — see `InstanceRecord.placements`. A
 * placement's world matrix is always `instancePoseMatrix ×
 * placementLocalMatrix`.
 *
 * Also manages sketch geometry for every document sketch (refreshAllSketches).
 */

import * as THREE from 'three'
import { LineSegments2 } from 'three/examples/jsm/lines/LineSegments2.js'
import { LineMaterial } from 'three/examples/jsm/lines/LineMaterial.js'
import type { ViewerKernelScene, ViewerMaterialJs, ViewerMeshJs } from '../viewer/kernel'
import { defaultFatLineContext, type FatLineContext, type FatSegmentsOpts } from './fatLine'
import { DEFAULT_MAX_TEXTURE_SIZE, DefDrawBatch, DefInstanceStates, makeDrawingBounds } from './defDrawing'
import {
  ctxOfObjectPlane,
  invalidatePlaneUnits,
  objectDrawingPlanes,
  readPlaneUnits,
  ringAllDrawn,
  type PlaneUnitsScene,
} from '../tools/planeUnitsCore'
import { bumpPickDocumentGeneration } from '../tools/pickPolicy'
import { readPreviewTint } from '../tools/previewTint'
import { DEPTH_BIAS } from './depthPolicy'
import { mapThroughPose, trianglesInVertexRange, triangulatePlanarLoop } from './faceCueGeometry'
import { drawKindFor, type DrawKind } from './drawKind'
import type { HealthOverlay } from '../health/healthReport'
import type { IsolationFade } from './isolation'
import { srgbColorsToLinear } from './colorSpace'
import { expandByVisibleObject } from './visibleBounds'
import { ARROW_LEN_TEXT_FRAC, arrowMaxLength, arrowWorldLength, cameraWorldPerPixelAt } from './annotationLayout'
import { facePlaneBasis, crossV3, normalizeV3, clamp, pushArrowChevron, type V3 } from './geoHelpers'
import type { SectionPlane } from './sectionManager'
import { inlineTextQuaternion, TextBillboard } from './TextBillboard'
import { applyGuideStipple, GUIDE_DEFAULT_STIPPLE } from './guideStipple'
import { GUIDE_COLOR } from './guideColors'
import { ReflectiveMaterial } from './reflectiveMaterial'
import { phongLook } from './pbrLook'
import { windowFor, guideReach, guideSpanOf, stretchToUse, guideOverlayPositions, GUIDE_POINT_MARKER_HALF_SIZE, type GuideWindow } from './guideWindow'

/** What `updateGuideExtents` needs to know about the live camera. */
export interface GuideView {
  /** The orbit target. */
  focus: [number, number, number]
  /** The camera position. */
  eye: [number, number, number]
  /** Unit view direction. */
  dir: [number, number, number]
  /** World length of the viewport's longer side at the focus. */
  spanAtFocus: number
  perspective: boolean
}
import { axisDashGapWorldFromWorldPerPixel } from './math'
import { DEFAULT_PRECISION, formatLengthWith } from '../units/lengthFormat'
import {
  computeLineLabelLayout,
  LINE_BREAK_PADDING_FRAC,
  pickOutsideEnd,
  buildRadialGeometry,
  pushCenterTick,
  CENTER_TICK_HALF,
} from './annotationLayout'
import { applyAffineToPoint } from '../tools/transformMath'
import { writeFrameUvs, type UvFrameComponents } from '../tools/uvFrameMath'
import { shownAnnotationIds } from './shownAnnotations'
import { WorldBatches } from './worldBatches'

/** Default neutral face color (matches DEFAULT_MATERIAL_RGBA in tessellate). */
const FACE_COLOR_DEFAULT = 0xcccccc
/** Edge color — dark for readability. */
const EDGE_COLOR = 0x1a1a1a
/** Edge color in X-ray and Wireframe on the dark theme. With no opaque face
 *  behind them most edges sit on the dark canvas itself, where `EDGE_COLOR`
 *  all but vanishes; a light gray a step below the annotation ink
 *  (`ANNOTATION_COLOR.dark`) reads there and keeps dimensions distinct. */
export const EDGE_COLOR_SEE_THROUGH_DARK = 0xc4c9d0
/** Tangent edges (fillet rails) draw the edge color at half strength. */
const TANGENT_EDGE_OPACITY = 0.5
/** The cage wire of a Smooth object: a thin light-blue line over the surface. */
const CAGE_COLOR = 0x4db8ff
const CAGE_OPACITY = 0.7
/** Orange highlight for selected object edges (kept for selection; face fill
 *  uses material color). Exported so other tools that want the SAME
 *  selection-highlight semantics (FollowMeTool's picked-path highlight) reuse
 *  this one color rather than drifting a second copy of it. */
export const EDGE_COLOR_SELECTED = 0xffaa00
/** Red for the selected edges of a locked or frozen thing (fallback of the
 *  `--selection-locked` theme token): SketchUp's cue for a locked entity. */
export const EDGE_COLOR_SELECTED_LOCKED = 0xe5392e
/** Edge color of the placement the Paint tool would paint (hover). */
export const EDGE_COLOR_HOVER = 0xffd08a

/** The draw color language (fallbacks; the live values are the
 *  `--draw-*` theme tokens, read by `_readDrawColors`): drawing that belongs
 *  to no solid is blue ("free"), drawing that is part of a solid's face is
 *  orange ("attached"). */
const DRAW_FREE_FALLBACK = 0x2266cc
const DRAW_FREE_FILL_FALLBACK = 0x88aadd
const DRAW_ATTACHED_FALLBACK = 0xe0761c
const DRAW_ATTACHED_FILL_FALLBACK = 0xe8a66a
interface DrawColors {
  free: number
  freeFill: number
  attached: number
  attachedFill: number
}
/** Sketch line width in px (matches the `makeFatSegments` call in `refreshAllSketches`). */
const SKETCH_LINE_WIDTH_PX = 2.2
/** Imported (plain) sketch lines draw at the native edge width. */
const PLAIN_LINE_WIDTH_PX = 1
/** Section-cut outlines (where the active section passes through a solid):
 * heavy black lines on the plane, as SketchUp draws a cut profile, so a
 * post cut through reads as a square instead of vanishing into the floor
 * it stands on. */
const SECTION_CUT_COLOR = 0x000000
const SECTION_CUT_WIDTH_PX = 2.5
/** The widest cut outline a document style may ask for. */
const SECTION_CUT_WIDTH_MAX_PX = 12
/** Selected-sketch highlight width — deliberately bolder than the base
 * sketch-line width above so the orange overlay reads as clearly on top of
 * it rather than disappearing into (or under) it, worst case in light mode. */
const SKETCH_HIGHLIGHT_WIDTH_PX = 3.8
/** Make Solid's loose open-edge overlay: wider and later than the selection
 *  highlight it sits on (render order 999), so it stays visible. */
const LOOSE_HEALTH_WIDTH_PX = 7
const LOOSE_HEALTH_ORDER = 1000
/** Normal translucency of a sketch region fill. */
const SKETCH_REGION_OPACITY = 0.4
/**
 * A section widget's coverage rectangle, expressed in the plane's own
 * `(u, v)` basis (`facePlaneBasis(plane.normal)`) at `plane.origin`:
 * half-extents along `u`/`v` plus a center OFFSET from the origin — the
 * rectangle need not stay centered on the plane's own origin to fully cover
 * an off-center model (D1, section-plane-polish: an origin sitting near one
 * edge of the model needs the quad to reach much further on one side than
 * the other). `SectionPlaneTool`'s widget hit-test consumes the exact same
 * shape via `SceneRenderer.currentSectionWidgetCoverage()` so the clickable
 * region always matches what's actually drawn.
 */
export interface SectionWidgetCoverage {
  halfU: number
  halfV: number
  offsetU: number
  offsetV: number
}

/** Section-plane widget color — teal/cyan, distinct from the selection
 * orange and from Slice's purple preview (SliceTool.ts) so the two
 * cutting-plane-shaped tools never read as the same feature. Matches
 * `SectionPlaneTool`'s placement-preview color (kept as a literal in both
 * places rather than a cross-module import between viewport/ and tools/). */
const SECTION_WIDGET_COLOR = 0x00bcd4
/** Face opacity in X-ray mode (multiplies the material's own opacity). */
export const XRAY_FACE_OPACITY = 0.4

/** Whole-model render mode (View ▸ X-ray / Wireframe). One value, so the
 *  two see-through modes are mutually exclusive. */
export type RenderMode = 'shaded' | 'xray' | 'wireframe'

/** The mode after choosing `chosen` from the View menu or palette while in
 *  `current`: the chosen mode, or Shaded when it was already on. */
export function toggledRenderMode(current: RenderMode, chosen: Exclude<RenderMode, 'shaded'>): RenderMode {
  return current === chosen ? 'shaded' : chosen
}

/** The plain (unselected) edge color for a render mode and theme: light on
 *  the dark theme whenever faces no longer hide the canvas behind the edges
 *  (X-ray and Wireframe), the usual dark gray otherwise. */
export function edgeColorFor(mode: RenderMode, theme: 'light' | 'dark'): number {
  return mode !== 'shaded' && theme === 'dark' ? EDGE_COLOR_SEE_THROUGH_DARK : EDGE_COLOR
}

/** Fill opacity while the section is active (clipping) vs inactive (widget
 * shown, no clip — DESIGN §1/§4's active=solid vs inactive=dashed/dimmed).
 * Edges-first (D2, section-plane-polish): the fill is barely-there tinting,
 * not a readable surface — the outline (solid active / dashed inactive) and
 * the normal arrow carry the read, matching SketchUp's own section-plane
 * treatment. Inactive drops to fully transparent (0) rather than a dim
 * wash — the dashed outline alone says "not cutting." */
const SECTION_WIDGET_FILL_OPACITY_ACTIVE = 0.05
const SECTION_WIDGET_FILL_OPACITY_INACTIVE = 0.0
const SECTION_WIDGET_OUTLINE_OPACITY_INACTIVE = 0.55
/** Floor for the widget's half-extent (meters) so an empty or tiny scene
 * still gets a usable, visible frame. */
const SECTION_WIDGET_MIN_HALF_EXTENT = 0.5
/** Fractional margin added around the visible-scene extent the widget is
 * sized to cover (D1: "~5% margin") — keeps the outline clearly outside the
 * model rather than skimming its silhouette. */
const SECTION_WIDGET_COVERAGE_MARGIN = 0.05
/**
 * Opacity of entities faded out by the active editing context (isolation) —
 * siblings and the rest of the world while something is being edited.
 * SketchUp-style light dim: clearly present, clearly secondary, NOT the
 * former flat 0.15 (playtest Finding 2), which read as "both instances
 * nearly invisible" in light mode and left the edited instance itself
 * dimmed right alongside its siblings (the separate `_applyInstanceIsolation`
 * bug fixed alongside this). Tuned per theme, read the same way the rest of
 * the renderer reads it (`env.theme`) — a light canvas needs a touch
 * more opacity than a dark one to hold the same perceived "clearly present"
 * legibility.
 */
const CONTEXT_DIM_OPACITY: Record<'light' | 'dark', number> = {
  light: 0.65,
  dark: 0.55,
}
/**
 * Opacity of the context drawn around an isolated item (view-only isolation,
 * `setIsolationFade`): the rest of the containing group or component instance,
 * faded so the isolated object reads in place. Multiplies into whatever the
 * editing-context dim already applies; edges fade with it.
 */
export const ISOLATION_FADE_OPACITY = 0.25
/** Half-length (meters) a line guide is first built with, before the first
 *  frame's `updateGuideExtents` sizes it to the view (see guideWindow.ts). */
const GUIDE_INITIAL_HALF_LENGTH = 1
/** How much of the view a drawn guide covers either side of the focus, in
 *  multiples of the viewport's longer side at the focus's depth. */
const GUIDE_VIEW_SPAN = 2
/** Half-length of a guide line in a print overlay (meters): print pages
 *  render from their own cameras, so a window sized to the live view would
 *  crop them. */
const GUIDE_PRINT_HALF_LENGTH = 50

/**
 * One in-flight opacity tween owned by `setHiddenFaded`/`tickFades` (Shop
 * Mode's isolate fade). `kind`/`id` name the ONE object or MATERIALIZED
 * instance it drives — see `setHiddenFaded`'s doc comment for why a still-
 * batched instance never gets one of these (it would fade its batch-mates
 * too, since they share one `InstancedMesh` material). `hideOnComplete`
 * distinguishes a fade-OUT (reaching `toOpacity` 0 sets `group.visible =
 * false` and resets opacity to 1, the same baseline `_applyHidden` always
 * assumes) from a fade-IN (reaching `toOpacity` 1 needs no further action —
 * the group was already made visible up front, at the START of the tween,
 * so the fade-in reads as a fade instead of a hard pop).
 */
interface FadeTween {
  kind: 'object' | 'instance'
  id: bigint
  fromOpacity: number
  toOpacity: number
  startMs: number
  durationMs: number
  hideOnComplete: boolean
}

interface AnnotationArrow {
  tip: V3
  dir: V3
  perp: V3
  maxLen: number
}

/** Small marks sized on screen each frame, like the arrowheads: the extension
 * line overshoot (`from` along `dir`) and the radial centre cross. */
interface AnnotationScreenMarks {
  overshoots: { from: V3; dir: V3; maxLen: number }[]
  ticks: { center: V3; normal: V3; maxHalf: number }[]
}

/** Annotation line work in world space for the vector print path. */
export interface AnnotationDrawing {
  segments: number[]
  /** `pushDir` (radial labels only): the unit direction the label is pushed
   * along, past its anchor, so it clears the leader end. */
  labels: { position: [number, number, number]; text: string; detached: boolean; pushDir?: [number, number, number] }[]
  /** Arrowheads, left unsized: the vector page sizes them in paper
   * millimeters from its own label size (`maxLen` is the world-space cap). */
  arrows: { tip: [number, number, number]; dir: [number, number, number]; maxLen: number }[]
}

/**
 * Per-annotation CAMERA-INDEPENDENT render data (`SceneRenderer.annotationBase`,
 * populated by `refreshAnnotations()`): everything about how one live
 * annotation draws EXCEPT what depends on the current camera (the
 * dimension-line/label gap, dimensions-playtest2.md §2, and the
 * view-direction depth bias, §1) — those are computed fresh every frame by
 * `updateAnnotationBillboards()` from this data, with no wasm re-read.
 */
interface AnnotationRenderInfo {
  detached: boolean
  label: string
  /** In-plane text-alignment basis for a linear/radial dimension's label —
   * `null` for leader text (billboards) or a degenerate (near-zero)
   * alignment direction. */
  orient: { alignDir: V3; planeNormal: V3 } | null
  /** Segments that never move with the camera: extension lines + arrowheads
   * (linear), the measured run + centre tick + leader (radial), or the
   * plain leader (leader-text) — flat `[ax,ay,az,bx,by,bz, ...]` pairs. */
  fixed: number[]
  /** Arrowheads, sized on screen every frame (`updateAnnotationBillboards`):
   * tip, unit direction from the tip back along the line, in-plane unit
   * perpendicular, and the longest the head may be in world units. */
  arrows: AnnotationArrow[]
  marks: AnnotationScreenMarks
  /** Only for a LINEAR dimension: its raw (unbroken) dimension-line
   * endpoints, laid out fresh every frame around the current label size
   * (dimensions-playtest2.md §2 — the "break the line around its label"
   * fix). `null` for radial/leader-text, whose label already sits past the
   * end of a line rather than centered on one, so there's no "runs through
   * the label" defect to fix (see the fix's own report for this scoping
   * note).
   */
  dimLine: { a: V3; b: V3 } | null
  /** Base (unbiased, un-gap-adjusted) label anchor: the dimension line's
   * midpoint (linear) or the leader tip (radial/leader-text). */
  textAnchor: V3
}

/**
 * Dimension/leader-text annotation styling (docs/design/dimensions-text.md
 * "Rendering"). Colors match `theme/tokens.css`'s `--text-primary` (the
 * annotation's normal color, since dimension lines/text read as ordinary
 * document ink) and `--status-warning` (a DETACHED annotation's warning-
 * color cue — SketchUp's red-highlight convention for a dimension that
 * couldn't be re-anchored, docs/design/dimensions-text.md's associativity
 * section). three.js wants numeric hex, not the CSS custom property.
 */
const ANNOTATION_COLOR: Record<'light' | 'dark', number> = { dark: 0xe6e9ee, light: 0x23272e }
const ANNOTATION_WARNING_COLOR: Record<'light' | 'dark', number> = { dark: 0xe8c84a, light: 0xb8860b }
/** Fat-line width (px) for annotation lines — matches the sketch-line weight. */
const ANNOTATION_LINE_WIDTH_PX = 2.0
/** Nominal on-screen GLYPH height (px) for an annotation's measurement label
 * — the `screenPxHeight` a `TextBillboard` holds a REFERENCE DIGIT's visible
 * ink to (continuously, every frame, via `TextBillboard.update`'s
 * `glyphContentFraction` correction, calibrated from `'0'`'s measured ink,
 * not the font's em-box and not the label's own content — see that
 * function's doc comment) regardless of zoom. A readable default (Finding 1
 * of the first playtest round: the previous nominal value read as a blurry
 * ~10px in practice because it sized the padded canvas quad, not the glyph
 * ink, to a constant screen size; a later regression briefly recalibrated
 * against the font's em-box instead of real ink, which shrank digits back
 * toward unreadable — ~8-9px — before the reference-digit fix, Finding 1 of
 * the second playtest round). */
const ANNOTATION_TEXT_SCREEN_PX = 14
/** Extension lines run slightly past the dimension line (a fraction of the
 * offset's own length) — the small CAD-drafting overshoot convention. */
const ANNOTATION_EXTENSION_OVERSHOOT_FRAC = 0.12
/** On screen, the overshoot is a few pixels (capped by the fraction above)
 * and the radial centre cross is this many pixels from its middle to a tip
 * (capped to a fraction of the radius so it never outgrows a small circle). */
const ANNOTATION_OVERSHOOT_PX = 6
const ANNOTATION_CENTER_TICK_PX = 6
const ANNOTATION_CENTER_TICK_RADIUS_FRAC = 0.4
/** Dimension-line arrowhead length in screen pixels, tied to the label text
 * (0.9 of its glyph height, about 12.6 px) so heads and text scale as one.
 * The per-frame pass caps it so a dimension's heads never cover more than
 * 60 percent of the line (`arrowMaxLength`). */
const ANNOTATION_ARROW_LEN_PX = ARROW_LEN_TEXT_FRAC * ANNOTATION_TEXT_SCREEN_PX
/** Arrowhead half-width as a fraction of its length (a narrow, readable V). */
const ANNOTATION_ARROW_WIDTH_FRAC = 0.35
/**
 * renderOrder for annotation geometry. Annotations are DEPTH-TESTED, ordinary
 * document ink now (dimensions-playtest2.md §1 — findings 2/3: they used to
 * read above every committed geometry via `depthTest:false` + a high
 * renderOrder, which is what made them "visible through any model"). These
 * small, close-together renderOrder values are NOT the overlay trick the old
 * high numbers were — they only break ties among the annotation layers
 * themselves (line under highlight under text) at the ordinary band real
 * depth testing already puts them in; the actual "does an annotation show
 * through the model" question is now answered by the depth test plus a
 * coincident FACE's own `polygonOffset` recession (`DEPTH_BIAS.ANNOTATION`
 * is deliberately zero — see depthPolicy.ts), not by draw order. */
const ANNOTATION_LINE_RENDER_ORDER = 0
const ANNOTATION_LINE_DETACHED_RENDER_ORDER = 0
const ANNOTATION_HIGHLIGHT_RENDER_ORDER = 1
const ANNOTATION_TEXT_RENDER_ORDER = 2
/**
 * Guide-line dash/gap target sizes, in screen pixels — the same
 * screen-constant-pixel convention `AXIS_DASH_SCREEN_PX`/`AXIS_GAP_SCREEN_PX`
 * (Viewport.tsx) use for the origin axes' negative halves, via the same
 * `axisDashGapWorldFromWorldPerPixel` conversion (see `updateGuideDashScale`).
 *
 * This replaces a former flat `cameraDistance * 0.01` heuristic: that formula
 * scaled with raw camera-to-ORBIT-TARGET distance rather than the guide's own
 * on-screen extent or a fixed pixel size, and gave dash == gap (a 1:1 ratio),
 * which read as much longer and more prominent than the axes' tight, dash-
 * longer-than-gap dashing — the maintainer's "much too long" playtest note.
 * `GUIDE_GAP_SCREEN_PX` is deliberately shorter than `AXIS_GAP_SCREEN_PX` (5px
 * vs 7px) so guides read a touch bolder/denser than the axes at the same
 * dash length, without touching `linewidth` (see the doc comment below).
 */
const GUIDE_DASH_SCREEN_PX = 9
const GUIDE_GAP_SCREEN_PX = 5
/** Floors both dash and gap so neither collapses toward zero world size when
 * the camera sits right on top of the guide (mirrors `AXIS_DASH_MIN_WORLD`). */
const GUIDE_DASH_MIN_WORLD = 1e-5

/**
 * Touched-entity hints for a targeted (incremental) refresh — see
 * `SceneRenderer.refreshTouched`. All fields optional; ids the renderer does
 * not currently draw are ignored, and creations/deletions the caller cannot
 * enumerate (e.g. a through-cut splitting a solid in two) are still caught by
 * an id-set diff against the wasm scene.
 */
export interface RefreshTouched {
  /** Touched object ids — world objects AND definition members (a def-member
   * id invalidates its shared geometry cache and rebuilds its instanced
   * batches, i.e. every placement). */
  objectIds?: bigint[]
  /** Touched instance ids (e.g. a transformed placement). */
  instanceIds?: bigint[]
  /** Touched component definition ids — invalidates every member's shared
   * geometry and rebuilds all placements of the definition. */
  componentIds?: bigint[]
}

/** Disposable group for one object's faces + edges */
/** What the transform tools' hover highlight covers (`setHoverHighlight`). */
export interface HoverHighlight {
  objects: bigint[]
  instances: bigint[]
  /** Members of the placement being edited in place, by member object id. */
  member: { instance: bigint; memberIds: bigint[] } | null
  sketches: bigint[]
  /** Pose source for definition-owned sketches (see `setSelectedSketchInstance`). */
  sketchInstance: bigint | null
  /** Flat world segment endpoints of drawn shapes. */
  draftSegments: Float32Array
  guide: bigint | null
  /** A dimension or leader text, drawn in the annotations' own highlight
   *  batch (the Eraser's hover). */
  annotation?: bigint | null
}

interface ObjectMeshGroup {
  objectId: bigint
  facesMesh: THREE.Mesh
  edgesLines: THREE.LineSegments
  /** Thin tangent-edge lines (fillet rails); null when the object has none.
   *  Visible only while View ▸ Tangent Edges is on. */
  tangentLines: THREE.LineSegments | null
  /** The cage of a Smooth object, drawn as thin wire while a tool other than
   *  Select is active (setCageOverlay); null for an object with no Smooth
   *  level. */
  cageLines?: THREE.LineSegments | null
  group: THREE.Group
  /** The object's imprint overlay (imprints.ts): translucent fills over
   *  its drawn sub-faces plus fat sketch-blue lines over every drawn loop
   *  and chord run, so a shape drawn on a face reads as "not yet solid"
   *  exactly like a ground sketch. Rebuilt with the object; null when it
   *  carries no imprint. */
  imprints: THREE.Group | null
}

/**
 * One MATERIALIZED instance: a THREE.Group holding per-PLACEMENT meshes
 * (child transform = the placement's def-local pose; the group itself
 * carries the instance's own pose), at the instance pose. Only placements
 * that need per-instance state (selection color, isolation lighting,
 * transform preview) are materialized; everything else renders through
 * `MemberBatch`.
 */
interface InstanceMeshGroup {
  instanceId: bigint
  /** Member object id per placement, parallel to facesMeshes/edgesLines
   * (repeats included — a nested definition can place the same member more
   * than once). */
  memberIds: bigint[]
  group: THREE.Group
  /** Face meshes, one per placement, in the same order as memberIds */
  facesMeshes: THREE.Mesh[]
  edgesLines: THREE.LineSegments[]
  /** Tangent-edge lines parallel to edgesLines (null where a member has none). */
  tangentLines: (THREE.LineSegments | null)[]
}

/** Where one placed instance's rows are in the definition drawing. */
interface DefDrawRows {
  /** The instance's texel in the shared state texture. */
  slot: number
  /** Its rows, contiguous within each batch. */
  ranges: { batch: DefDrawBatch; start: number; count: number }[]
  /** World bounds of everything it draws. */
  box: THREE.Box3
  /** The state its fill rows were last written for. */
  visible: boolean
  dimmed: boolean
}

/** One definition's drawing, as every instance of it places it: each sketch
 *  at its pose into the definition's frame, and the lines' bounds there, per
 *  draw kind. */
interface DefDrawLayout {
  entries: { sketch: bigint; pose: number[] }[]
  boxes: Map<DrawKind, THREE.Box3>
}

/** One definition-owned sketch's geometry, before it is placed. */
interface DefSketchSource {
  kind: DrawKind
  segments: Float32Array
  fills: { region: bigint; positions: Float32Array }[]
  matrices: number[]
  slots: number[]
}

/** Order the batches are made in, so that where two kinds of line coincide
 *  the same one stays on top. */
const DEF_DRAW_KIND_ORDER: Record<DrawKind, number> = { free: 0, attached: 1, plain: 2 }

/** `a · b` for row-major 3×4 affines, in double precision. */
function composeAffine(a: ArrayLike<number>, b: ArrayLike<number>, out: number[]): void {
  for (let r = 0; r < 12; r += 4) {
    out.push(
      a[r] * b[0] + a[r + 1] * b[4] + a[r + 2] * b[8],
      a[r] * b[1] + a[r + 1] * b[5] + a[r + 2] * b[9],
      a[r] * b[2] + a[r + 1] * b[6] + a[r + 2] * b[10],
      a[r] * b[3] + a[r + 1] * b[7] + a[r + 2] * b[11] + a[r + 3],
    )
  }
}

/** Whether a member draws any painted back (see `MemberGeometry.groupBacks`). */
function hasBackPaint(g: MemberGeometry): boolean {
  return g.groupBacks.some((b) => b === 1)
}

/** Shared per-member typed arrays pulled once across the wasm boundary. */
interface MemberGeometry {
  positions: Float32Array
  normals: Float32Array
  indices: Uint32Array
  colors: Float32Array
  uvs: Float32Array
  groupMaterialIds: BigUint64Array
  groupStarts: Uint32Array
  groupCounts: Uint32Array
  /** Which groups draw painted backs (see `_buildMaterialArray`). */
  groupBacks: Uint8Array
  edgePositions: Float32Array
  /** Tangent joints (fillet rails), drawn only with View ▸ Tangent Edges. */
  tangentEdgePositions: Float32Array
  /** Whether the member object encloses a volume — drives double-sided
   * rendering for open (non-watertight) shells (see `_bucketTag`). */
  watertight: boolean
}

/**
 * Bucket for one instanced batch: 'F' = watertight, normal pose with
 * orthogonal columns (FrontSide, smooth-capable); 'G' = watertight, normal
 * SHEARED pose (FrontSide, flat-shaded — see below); 'B' = watertight, reflected pose
 * (det < 0 flips winding, so BackSide); 'D' = non-watertight member
 * (DoubleSide — culling off, so normal and reflected placements share one
 * bucket); 'R' = non-watertight member with painted backs under a reflected
 * pose (DoubleSide too, but its painted backs, drawn one-sided, flip to
 * BackSide like 'B').
 *
 * Shading rule (the true-curves design, review follow-up): only the 'F'
 * bucket renders the tessellator's per-vertex analytic normals. The
 * InstancedMesh shader transforms normals by `mat3(instanceMatrix)` with a
 * squared-column-norm compensation that is the true inverse-transpose
 * exactly for matrices with orthogonal columns (a rotation times a scale
 * along the axes, uniform or not: a toilet tank a SketchUp model stretches
 * by a sixth shades as smooth as an unstretched one) — three.js's own chunk
 * says "shear transforms in the instance matrix are not supported" — so
 * sheared poses ('G') would shade smooth-but-WRONG. And the 'B' bucket's BackSide
 * material defines FLIP_SIDED, which negates the transformed normal in the
 * vertex shader: a mirrored batch with attribute normals lights inside-out
 * even though the mirror maps the normals themselves correctly. 'D' mixes
 * reflected and non-reflected slots under DOUBLE_SIDED's camera-facing
 * flip, which equally disagrees with attribute normals on mirrored slots.
 * All three therefore use `flatShading` (screen-space derivative normals —
 * geometrically exact for ANY pose): honest degradation, faceted-but-right
 * rather than smooth-but-wrong, mirroring the kernel's map-or-drop posture
 * (tangent snaps are likewise dropped under non-similarity poses).
 * Materialized instances are unaffected: their pose rides the object
 * matrix, whose CPU-side `normalMatrix` is a true inverse-transpose, so
 * they shade smooth under every pose including mirrors and shears.
 */
type BucketTag = 'F' | 'G' | 'B' | 'D' | 'R'

/**
 * One GPU batch: every non-materialized placement of one definition member
 * sharing a side bucket. Faces are a single THREE.InstancedMesh carrying the
 * member's material array + geometry groups (one instanced draw per material
 * group); edges are one LineSegments over an InstancedBufferGeometry whose
 * per-instance 3×4 pose rows (imRow0..2) are consumed by a patched
 * LineBasicMaterial (three.js has no instanced LineSegments).
 */
interface MemberBatch {
  memberId: bigint
  side: THREE.Side
  mesh: THREE.InstancedMesh
  edges: THREE.LineSegments
  /** Tangent-edge soup sharing the pose rows below; null when the member has none. */
  tangent: THREE.LineSegments | null
  /** Per-instance pose rows for the edge shader, one vec4 per row. */
  edgeRows: [THREE.InstancedBufferAttribute, THREE.InstancedBufferAttribute, THREE.InstancedBufferAttribute]
  /** Slot ownership: slot i belongs to instance `slots[i].instanceId`'s
   * `placementIndex`-th entry in that instance's `InstanceRecord.placements`
   * (a nested definition can place the same member object more than once
   * under one instance, so an instance may own several slots in the SAME
   * batch — one per placement). A hidden or materialized instance keeps
   * every slot it owns (written degenerate — zero linear part draws
   * nothing) so restoring it is a matrix write, not a rebuild. */
  slots: { instanceId: bigint; placementIndex: number }[]
  /** instanceId → the slot indices it owns in this batch, in the same order
   * as that placement's occurrences in `InstanceRecord.placements` (i.e. the
   * order `_rebuildMemberBatches` encountered them) — a repeated member maps
   * positionally, k-th occurrence → `slotOf.get(id)[k]`. */
  slotOf: Map<bigint, number[]>
  /** Slots currently written degenerate (hidden/materialized). Bounds
   * computation skips these — a suppressed placement must not contribute
   * even its translation point to zoom-extents or culling volumes. */
  suppressedSlots: Set<number>
}

/** One definition member placed by an instance: which member object, its
 * DEF-LOCAL pose (identity for a flat definition; a nested definition's own
 * internal placement otherwise), and the two bucket flags of its EFFECTIVE
 * (composed) pose. The placement's world matrix is `InstanceRecord.matrix ×
 * localMatrix` (module doc), and `reflected`/`orthogonal` are derived from that
 * SAME composed matrix, not from either factor alone — a nested definition's
 * local pose can independently mirror or shear a placement even when the
 * outer instance pose is a plain identity/translation, so bucketing by the
 * outer pose alone would land a mirrored nested member in the wrong
 * (non-BackSide) bucket and render it inside-out (review finding). */
interface Placement {
  memberId: bigint
  localMatrix: THREE.Matrix4
  /** det(linear part of the COMPOSED pose) < 0 — reflected placements land
   * in the 'B' bucket (see `BucketTag`). */
  reflected: boolean
  /** The COMPOSED pose's linear part has orthogonal columns (a rotation
   * times a scale along the axes, mirrored or not) — only these poses may
   * render smooth per-vertex normals in a batch (see `BucketTag`). */
  orthogonal: boolean
  /** The definition shows this placement: no member on its path is
   * user-hidden or on a hidden tag (kernel `instance_expanded_shown`; a
   * hidden member is hidden in every placement of its definition). A
   * hidden placement keeps its batch slot, suppressed like a hidden
   * instance's. Re-read on every `setHidden`. */
  shown: boolean
  /** The material this placement's member inherits from the placements
   * above it (kernel `instance_expanded_inherited`; `NO_INHERITED` for
   * none): faces with neither their own paint nor an Object base show it.
   * Part of the member's geometry and batch keys, since the tessellator
   * bakes it into the vertex colors and material groups. */
  inherited: bigint
}

/** `u64::MAX`, the kernel's "no inherited material" sentinel. */
const NO_INHERITED = 0xffff_ffff_ffff_ffffn

/** Renderer-side book-keeping for one placement, batched or materialized. */
interface InstanceRecord {
  instanceId: bigint
  componentId: bigint
  /** Every expanded leaf placement of this instance's definition, in the
   * kernel's `instance_expanded_members`/`instance_expanded_local_poses`
   * order — repeats are real (see `Placement`). Bucket flags
   * (`reflected`/`orthogonal`) live PER PLACEMENT, not here — a repeated member
   * can straddle two different buckets under one instance (module doc). */
  placements: Placement[]
  /** Distinct member object ids across `placements`, for call sites that
   * only care about batch/geometry membership (cache invalidation, "does
   * this instance draw member X at all") and not per-placement pose. */
  memberIds: bigint[]
  /** Full 4×4 pose built from the kernel's row-major 3×4 — the OUTER
   * instance pose only, before composing with any placement's local pose. */
  matrix: THREE.Matrix4
}

/** Scratch matrix for slot writes (module-level to avoid per-write alloc). */
const _slotMatrix = new THREE.Matrix4()
/** Scratch matrix for composing outer × local poses when deriving a fresh
 * placement's bucket flags (`_composeRowMajorPose`) — kept separate from
 * `_slotMatrix` so the pull path (record construction) and the write path
 * (slot matrix writes) never alias the same scratch object. */
const _composeScratch = new THREE.Matrix4()

/** A THREE matrix from a row-major 3×4 affine (12 floats, the kernel's
 *  `instance_pose` / `component_sketch_frame` layout). */
function rowMajorToMatrix4(a: ArrayLike<number>): THREE.Matrix4 {
  return new THREE.Matrix4().set(
    a[0], a[1], a[2], a[3],
    a[4], a[5], a[6], a[7],
    a[8], a[9], a[10], a[11],
    0, 0, 0, 1,
  )
}
/** Scratch bounds for the live-slots-only batch bounds computation. */
const _boundsBox = new THREE.Box3()
const _boundsSphere = new THREE.Sphere()
const _boundsPoint = new THREE.Vector3()

/** A committed face's material: Phong, or standard (physically based) for a
 *  reflective material in realistic mode. `userData.kind` records which. */
type FaceMaterial = THREE.MeshPhongMaterial | THREE.MeshStandardMaterial
type FaceKind = 'phong' | 'standard'

/** What `SceneRenderer.beginPrintPass` reshapes the live scene into. */
export interface PrintPassOptions {
  style: 'shaded' | 'lineart'
  /** Selection extent: only these ids stay visible (null = everything visible). */
  restrictTo: { objects: Set<bigint>; instances: Set<bigint> } | null
  includeGuides: boolean
  /** Device-pixel width for sketch lines during the pass (the print's edge
   * weight — a sketch line should not print heavier than an object edge).
   * Omit to leave sketch widths to the caller's fat-line scaling. */
  sketchLineWidthPx?: number
  /** Replace the hidden sets for the pass (a Scene's resolved leaf sets —
   * authoritative, may unhide what the live view hides). */
  hiddenOverride?: { objects: bigint[]; instances: bigint[] } | null
}

/** Scratch for `cutTrianglesInto`. */
const _cutA = new THREE.Vector3()
const _cutB = new THREE.Vector3()
const _cutC = new THREE.Vector3()

/**
 * Append the segments where `plane` crosses the triangles of `geometry`
 * (placed by `matrix`) to `out`, six numbers per segment. A triangle with
 * vertices on both sides yields the segment between its two crossing
 * edges; one touching or lying in the plane yields nothing (its neighbors
 * across the plane draw that line), so a closed solid's cut is its
 * boundary loops, each edge once per face that crosses.
 */
function cutTrianglesInto(
  out: number[],
  geometry: THREE.BufferGeometry,
  matrix: THREE.Matrix4,
  plane: THREE.Plane,
): void {
  const pos = geometry.getAttribute('position')
  if (pos === undefined) return
  const index = geometry.getIndex()
  const count = index !== null ? index.count : pos.count
  const corner = (k: number): number => (index !== null ? index.getX(k) : k)
  const pts = [_cutA, _cutB, _cutC]
  const d = [0, 0, 0]
  for (let t = 0; t + 2 < count; t += 3) {
    for (let k = 0; k < 3; k++) {
      pts[k].fromBufferAttribute(pos, corner(t + k)).applyMatrix4(matrix)
      d[k] = plane.distanceToPoint(pts[k])
    }
    const neg = (d[0] < 0 ? 1 : 0) + (d[1] < 0 ? 1 : 0) + (d[2] < 0 ? 1 : 0)
    if (neg === 0 || neg === 3) continue
    let found = 0
    const seg = [0, 0, 0, 0, 0, 0]
    for (let k = 0; k < 3; k++) {
      const j = (k + 1) % 3
      if (d[k] < 0 === d[j] < 0) continue
      const s = d[k] / (d[k] - d[j])
      const a = pts[k]
      const b = pts[j]
      seg[found * 3] = a.x + (b.x - a.x) * s
      seg[found * 3 + 1] = a.y + (b.y - a.y) * s
      seg[found * 3 + 2] = a.z + (b.z - a.z) * s
      found++
      if (found === 2) break
    }
    if (found < 2) continue
    const dx = seg[3] - seg[0]
    const dy = seg[4] - seg[1]
    const dz = seg[5] - seg[2]
    if (dx * dx + dy * dy + dz * dz < 1e-16) continue
    out.push(seg[0], seg[1], seg[2], seg[3], seg[4], seg[5])
  }
}

/**
 * What a `SceneRenderer` takes from whoever hosts it. Every field is
 * optional: a missing one gets a fixed default that reads no setting and
 * nothing from the page. The app's values come from `appSceneEnv()`.
 *
 * `theme`, `formatLength` and `reducedMotion` are asked each time they are
 * needed, so a host that changes one follows up as it does for any other
 * change: `refreshAnnotations()` after a unit change,
 * `refreshThemeDependentIsolation()` and `setEdgeTheme()` after a theme
 * change.
 */
export interface SceneRendererEnv {
  /** The resolved theme. Default: light. */
  theme?: () => 'light' | 'dark'
  /** The text of a measured length (meters) in a dimension's label.
   *  Default: meters at the meter format's default precision, `en-US`. */
  formatLength?: (meters: number) => string
  /** Whether animation is to be skipped. Default: no. */
  reducedMotion?: () => boolean
  /** Whether lines and regions drawn on a solid's face and never pushed get
   *  their overlay. Default: yes. */
  imprintOverlay?: boolean
  /** Whether a sketch attached to an Object's face (its edges owned by an
   *  Object, `sketch_owner_object` set) draws: its lines and region fills,
   *  at the top level and under a placed component. Off, those sketches are
   *  not built at all, so they neither draw nor count toward the bounds.
   *  Free and imported drawing draws either way. The imprint overlay uses the
   *  same ink but has its own switch (`imprintOverlay`); turn both off to
   *  draw neither. Default: yes. */
  attachedSketches?: boolean
  /** The fat-line context every line this renderer makes belongs to (D16).
   *  Default: the main viewport's. */
  fatLines?: FatLineContext
  /** Called when a texture image finishes decoding, so a host that renders
   *  on demand can draw it. Default: nothing. */
  onTextureLoaded?: () => void
  /** World objects from which on they are drawn in merged buffers. Default:
   *  `WORLD_BATCH_MINIMUM`. */
  worldBatchMinimum?: number
  /** The largest texture side to use for the drawings inside components.
   *  Default: 2048, which every WebGL2 context supports. */
  maxTextureSize?: number
  /** The prefiltered environment reflective materials reflect, asked for
   *  only in realistic mode, each time such a material is built. The host
   *  owns the texture: it creates it, disposes it, and calls `refresh()`
   *  after replacing it. Null means none is available, and every face then
   *  draws as with the mode off. Default: none. */
  reflectionEnvironment?: () => THREE.Texture | null
}

const DEFAULT_ENV: Required<Omit<SceneRendererEnv, 'fatLines' | 'worldBatchMinimum'>> = {
  theme: () => 'light',
  // oxlint-disable-next-line lingui/no-unlocalized-strings -- format and locale codes
  formatLength: (meters) => formatLengthWith(meters, 'm', DEFAULT_PRECISION.m, 'en-US'),
  reducedMotion: () => false,
  imprintOverlay: true,
  attachedSketches: true,
  onTextureLoaded: () => {},
  maxTextureSize: DEFAULT_MAX_TEXTURE_SIZE,
  reflectionEnvironment: () => null,
}

/** The kernel as stored: a targeted refresh, which only an editing host
 *  runs, also asks a touched component for its member objects. */
type RendererKernel = ViewerKernelScene & {
  component_member_objects?(component: bigint): BigUint64Array
}

export class SceneRenderer {
  private scene: THREE.Scene
  private wasmScene: RendererKernel
  private readonly env: Required<Omit<SceneRendererEnv, 'fatLines' | 'worldBatchMinimum'>>

  /** Parent group for all object geometry */
  readonly objectsGroup: THREE.Group
  /** Parent group for sketch lines/regions */
  readonly sketchGroup: THREE.Group
  /** Parent group for all instance geometry */
  readonly instancesGroup: THREE.Group
  /** Parent group for construction guide geometry */
  readonly guidesGroup: THREE.Group
  /** View ▸ Tangent Edges: whether tangent-edge lines draw. */
  private tangentEdgesVisible = false
  /** Whether a Smooth object's cage wire draws (any tool but Select). */
  private cageOverlayVisible = false
  /** Parent group for dimension/leader-text annotation geometry
   * (docs/design/dimensions-text.md), beside `guidesGroup`. */
  readonly annotationsGroup: THREE.Group

  private objectGroups: Map<bigint, ObjectMeshGroup> = new Map()
  /** What of `objectGroups` is drawn in merged buffers in a large model.
   *  Whatever changes an object's look, visibility or buffers says so to it
   *  (`touch`, `touchAll`). */
  private readonly worldBatches: WorldBatches
  /** Fillet preview masks: for each masked object, the original index
   *  buffer and material groups to restore, and the face set the current
   *  filtered buffer was built for (so a pointer move that keeps the same
   *  faces masked costs nothing). */
  private faceMasks: Map<
    bigint,
    {
      index: THREE.BufferAttribute
      groups: { start: number; count: number; materialIndex: number }[]
      key: string
    }
  > = new Map()
  /** MATERIALIZED instances only (selected / isolation-lit / transform-preview
   * placements pulled out of their batch), keyed by instance id. All the
   * per-instance mutation paths (_applyInstanceColors, _setInstanceOpacity,
   * getInstanceGroup) operate on this map and therefore only ever touch
   * materialized placements. */
  private instanceGroups: Map<bigint, InstanceMeshGroup> = new Map()
  /** Every rendered placement, batched or materialized, keyed by instance id. */
  private instanceRecords: Map<bigint, InstanceRecord> = new Map()
  /** Instanced batches, keyed `${memberId}|${BucketTag}|${inherited}`. Batch geometry and
   * materials are owned per batch and disposed on rebuild/removal. */
  private batches: Map<string, MemberBatch> = new Map()
  /** Instances materialized on demand by `getInstanceGroup` (transform
   * preview). Cleared on the next refresh/refreshTouched — the commit that
   * follows a preview — so they restore to their batch. */
  private previewMaterialized: Set<bigint> = new Set()
  /** The Paint tool's hovered placement (`setHoveredInstance`), or null. */
  private hoveredInstance: bigint | null = null
  /**
   * Shared typed-array cache for definition member objects.
   * Keyed by member object id, then by the material the placement passes
   * down (`Placement.inherited` — the same member drawn under a painted
   * placement is a different mesh); dropping a member id drops every
   * inherited variant at once. The raw arrays are shared across every consumer
   * (batches, materialized groups), but each consumer creates its own
   * BufferAttribute wrappers (so that geometry.dispose() on one does not delete
   * GPU buffers shared with another — three.js ties GPU buffer lifetime to the
   * BufferAttribute, not to the underlying TypedArray).
   * Invalidated when a component definition is edited (refreshInstances re-builds it).
   */
  private memberGeometryCache: Map<bigint, Map<bigint, MemberGeometry>> = new Map()
  /** Called once when an object cannot be tessellated and is left out. */
  onUnrenderable: (() => void) | null = null
  private unrenderableNotified = false

  /**
   * THREE.Texture cache, keyed by material id (as string). Built once per id
   * and shared across instances so we never duplicate GPU texture objects.
   */
  private textureCache: Map<string, THREE.Texture> = new Map()
  /** Free (blue) sketch edges: world sketches, detached shapes, group-held. */
  private sketchLines: LineSegments2 | null = null
  /** Edges of object-owned sketches (part of a solid's face): orange. */
  private sketchLinesAttached: LineSegments2 | null = null
  /** Edges of imported sketches that have not been drawn on since: plain edge ink. */
  private sketchLinesPlain: LineSegments2 | null = null
  /** The current draw-color tokens (see `_readDrawColors`). */
  private drawColors: DrawColors = this._readDrawColors()
  /** Whether a node is frozen (locked, or inside something locked): its
   *  selected edges draw in the locked red. Pushed by the Viewport. */
  private frozenResolver: ((kind: 'object' | 'instance', id: bigint) => boolean) | null = null
  setFrozenResolver(fn: ((kind: 'object' | 'instance', id: bigint) => boolean) | null): void {
    this.frozenResolver = fn
  }
  /** The selected-edge color of one node: the locked red, or the usual orange. */
  private _selectedColor(kind: 'object' | 'instance', id: bigint): number {
    if (this.frozenResolver !== null && this.frozenResolver(kind, id)) {
      return readPreviewTint('--selection-locked', EDGE_COLOR_SELECTED_LOCKED)
    }
    return EDGE_COLOR_SELECTED
  }
  /** Re-color the selection after a lock changed (nothing else did). */
  refreshSelectionColors(): void {
    for (const id of this.selectedObjectIds) this._applyObjectColors(id, true)
    for (const id of this.instanceGroups.keys()) {
      if (id === this.selectedMemberInstance) this._applyInstanceMemberColors(id)
      else this._applyInstanceColors(id, this.selectedInstanceIds.includes(id))
    }
  }
  /** One fill mesh per sketch region, keyed by `${sketchHandle}:${regionHandle}`
   *  (region handles are per-sketch, so they can collide across sketches). */
  private sketchRegionMeshes: Map<string, THREE.Mesh> = new Map()
  /** Rendered definition-owned sketches (component-edit-parity.md Finding 1):
   *  one batch per sketch, drawn once per placement (see `defDrawing.ts`). */
  private defDrawBatches: Map<bigint, DefDrawBatch> = new Map()
  /** The rows each instance has in those batches, keyed by instance id. */
  private defDrawRows: Map<bigint, DefDrawRows> = new Map()
  private defDrawStates: DefInstanceStates | null = null
  /** Carries the placed drawing's extent; the batches report none. */
  private defDrawBounds: ReturnType<typeof makeDrawingBounds> | null = null
  /** Merged LineSegments for every dashed line guide. */
  private guideLines: THREE.LineSegments | null = null
  /** Per line guide, in `guideLines` segment order: its origin, unit
   *  direction, and the stretch of it currently drawn. */
  private guideDefs: { o: [number, number, number]; d: [number, number, number]; lo: number; hi: number; stipple: number; win: GuideWindow | null }[] = []
  /** Last dash size applied to `guideLines` (screen-constant); -1 = none yet. */
  private lastGuideDashSize = -1
  /** Merged LineSegments for every point guide's cross marker. */
  private guideMarkers: THREE.LineSegments | null = null
  /** The currently selected guides, drawn as a bright overlay. */
  private selectedGuideIds: readonly bigint[] = []
  /** Highlight overlay (solid bright lines/crosses) for `selectedGuideIds`. */
  private guideHighlight: THREE.LineSegments | null = null

  /** Batched fat-line geometry for every live, non-detached annotation's
   * dimension/extension/leader lines + arrowheads (one draw call). */
  private annotationLines: LineSegments2 | null = null
  /** Same, for every live DETACHED annotation (rendered in the warning color). */
  private annotationLinesDetached: LineSegments2 | null = null
  /** Bright overlay for the currently selected annotation's lines. */
  private annotationHighlight: LineSegments2 | null = null
  /** One text quad per live annotation, keyed by annotation id — billboarded
   * (leader text) or oriented in-plane (linear/radial dimensions), per
   * `updateAnnotationBillboards`. */
  private annotationBillboards: Map<bigint, TextBillboard> = new Map()
  /** Per-annotation CAMERA-INDEPENDENT render data — populated by
   * `refreshAnnotations()` (a wasm read, so kept off the per-frame path),
   * read every frame by `updateAnnotationBillboards()` to lay out the
   * things that DO depend on the camera: the dimension-line/label gap
   * (dimensions-playtest2.md §2) and the view-direction depth bias (§1). */
  private annotationBase: Map<bigint, AnnotationRenderInfo> = new Map()
  /** Per-annotation readability-flip state from the last frame's
   * `inlineTextQuaternion` call (`TextBillboard.ts`'s screen-space rule) —
   * carried forward so its edge-on guard (baseline viewed screen-on) can
   * hold the previous decision instead of guessing, avoiding oscillation. */
  private annotationFlipState: Map<bigint, boolean> = new Map()
  /** The currently selected annotations, drawn as a bright overlay. */
  private selectedAnnotationIds: ReadonlySet<bigint> = new Set()

  /** Currently selected sketch ids, drawn as a bright overlay. */
  private selectedSketchIds: bigint[] = []

  /** Instance whose pose maps the selected definition-owned sketch geometry
   * into world space; null for ordinary world sketches. */
  private selectedSketchInstance: bigint | null = null
  /**
   * Highlight overlay (solid bright lines) for `selectedSketchIds`. A fat
   * `LineSegments2` (not a plain `THREE.LineSegments`) — normal sketch lines
   * are already fat (`sketchLines`, ~2.2px via `makeFatSegments`), and WebGL
   * ignores `linewidth` on a plain `LineBasicMaterial` (always renders 1px),
   * so the old plain-line highlight was thinner than the lines it was meant
   * to highlight and read as nearly invisible, worst in light mode
   *.
   */
  private sketchHighlight: LineSegments2 | null = null
  /** Selected drawn shapes (planeUnits.ts refs) as flat WORLD segment
   *  endpoints, and their bright overlay. */
  private selectedDraftSegments: Float32Array = new Float32Array(0)
  private imprintHighlight: LineSegments2 | null = null
  /** Model Health's rim overlay (`setHealthOverlay`): the listed rows' rims
   *  and the current finding's, as fat lines in `sketchGroup`. */
  private healthOverlay: HealthOverlay | null = null
  /** (a) every listed rim — rebuilt only when the listed ids / warn ids / rev change. */
  private healthRimLines: LineSegments2[] = []
  /** (b) the current finding + Close preview — rebuilt alone on each step / hover. */
  private healthFocusLines: LineSegments2[] = []
  /** (c) Mend preview dots (points that would merge / split), with (b). */
  private healthPointClouds: THREE.Points[] = []
  /** Last known watertight state per object */
  private watertightMap: Map<bigint, boolean> = new Map()
  /** Currently selected object ids (ordered; may include non-object entities,
   *  which simply match no group). */
  private selectedObjectIds: bigint[] = []
  /** Currently selected instance ids */
  private selectedInstanceIds: bigint[] = []
  private selectedMemberInstance: bigint | null = null
  private selectedMemberIds: bigint[] = []
  /** The transform tools' hover highlight (`setHoverHighlight`) and the
   *  overlay group it draws into; the shared edge material is rebuilt with it.
   *  The group is readable so `captureFrame` can leave the pre-click
   *  feedback out, as the print pass does. */
  private hover: HoverHighlight | null = null
  readonly hoverGroup: THREE.Group
  private hoverEdgeMaterial: THREE.LineBasicMaterial | null = null
  /**
   * Active lit set for isolation: null = top level (nothing dimmed);
   * Set<bigint> = the leaf object ids that stay fully lit; all others dim.
   * Sketches dim whenever the lit set is not null.
   */
  private activeLitSet: Set<bigint> | null = null
  /**
   * Active lit instance set for isolation: null = top level (no isolation);
   * Set<bigint> = instance ids that stay fully lit; all others dim.
   */
  private activeLitInstanceSet: Set<bigint> | null = null
  /** Object ids that are hidden (group.visible = false). Session-only. */
  private hiddenObjectIds: Set<bigint> = new Set()
  /** Instance ids that are hidden (group.visible = false). Session-only. */
  private hiddenInstanceIds: Set<bigint> = new Set()
  /** View-only isolation's faded context (`setIsolationFade`): hidden for
   *  interaction (it is in the hidden sets above) yet drawn at
   *  `ISOLATION_FADE_OPACITY`. Null when nothing is isolated. */
  private isolationFade: IsolationFade | null = null
  /** The user's own hidden sets under isolation — what a print pass shows
   *  instead of the isolated view. */
  private isolationBaseHidden: { objects: ReadonlySet<bigint>; instances: ReadonlySet<bigint> } | null = null
  /** See `setRestBaseHidden`. */
  private restBaseHidden: { objects: ReadonlySet<bigint>; instances: ReadonlySet<bigint> } | null = null
  /** In-flight opacity tweens started by `setHiddenFaded` (Shop Mode's
   *  isolate fade, design_handoff_shop_mode/README.md §4), keyed by
   *  `` `${kind}:${id}` ``. Advanced once per rendered frame by `tickFades`
   *  (called from `Viewport.tsx`'s render loop only while non-empty — see
   *  its own call site). Empty for the entire lifetime of every OTHER
   *  renderer (the plain editor never calls `setHiddenFaded`), so this is a
   *  zero-cost `Map.size` check on the editor's hot path. */
  private fadeTweens: Map<string, FadeTween> = new Map()

  /** Parent group for the section-plane widget overlay (DESIGN §4) —
   * NEVER visited by `_forEachSolidMaterial`, so it is excluded from
   * clipping by construction, like every other overlay. */
  readonly sectionGroup: THREE.Group
  /** The active clip Plane, or null when no section is placed OR the
   * placed one is inactive (DESIGN §1's "Active Cut" — inactive shows the
   * widget but clips nothing). Every solid material's `clippingPlanes`
   * array references this EXACT object, so `updateSectionPlaneOffset`
   * mutates it in place for a sweep without touching any material. */
  private sectionClipPlane: THREE.Plane | null = null
  /** The rendered widget (frame + arrow), or null when no section is placed. */
  private sectionWidget: THREE.Group | null = null
  /** The section plane most recently passed to `setSectionPlane` /
   * `updateSectionPlaneOffset` — kept so a later geometry rebuild
   * (`_syncMaterialized`, via `_resizeSectionWidget`) can re-size the
   * widget to newly-changed scene bounds without the caller re-supplying
   * the plane (D1 staleness fix). Mirrors `sectionClipPlane`'s role for the
   * clip side of the same state. */
  private currentSectionPlane: SectionPlane | null = null
  /** The coverage rectangle the CURRENT `sectionWidget` was last sized to —
   * cached from the last rebuild so `SectionPlaneTool`'s hit-test
   * (`currentSectionWidgetCoverage()`) reads it live on every pointer
   * move/click without re-walking the scene graph, and is always in sync
   * with whatever the widget last resized to. */
  private sectionWidgetCoverageCache: SectionWidgetCoverage | null = null
  /** Parent group for the section-cut outlines: an overlay like the
   * widget, never visited by `_forEachSolidMaterial`, so never clipped. */
  readonly sectionCutGroup: THREE.Group
  /** The cut outlines for the current active clip, or null when there is
   * no active clip or it passes through nothing drawn. */
  private sectionCutLines: LineSegments2 | null = null
  /** The outlines need rebuilding before the next frame: the plane, the
   * geometry or what is hidden changed since they were last built. Many
   * such changes land per frame (a rebuild path hides, resizes and
   * reasserts in a row), and each rebuild walks every triangle, so the
   * work is done once, in `tickFades` — the per-frame hook the render loop
   * already calls before drawing. */
  private sectionCutDirty = false
  /** The cut outline's color and width (a document style's own, else Hew's). */
  private sectionCutColor = SECTION_CUT_COLOR
  private sectionCutWidthPx = SECTION_CUT_WIDTH_PX

  /** The fat-line context every line this renderer makes belongs to (D16). */
  private readonly fatLines: FatLineContext

  constructor(threeScene: THREE.Scene, wasmScene: ViewerKernelScene, env: SceneRendererEnv = {}) {
    this.scene = threeScene
    this.wasmScene = wasmScene
    this.env = {
      theme: env.theme ?? DEFAULT_ENV.theme,
      formatLength: env.formatLength ?? DEFAULT_ENV.formatLength,
      reducedMotion: env.reducedMotion ?? DEFAULT_ENV.reducedMotion,
      imprintOverlay: env.imprintOverlay ?? DEFAULT_ENV.imprintOverlay,
      attachedSketches: env.attachedSketches ?? DEFAULT_ENV.attachedSketches,
      onTextureLoaded: env.onTextureLoaded ?? DEFAULT_ENV.onTextureLoaded,
      maxTextureSize: env.maxTextureSize ?? DEFAULT_ENV.maxTextureSize,
      reflectionEnvironment: env.reflectionEnvironment ?? DEFAULT_ENV.reflectionEnvironment,
    }
    this.fatLines = env.fatLines ?? defaultFatLineContext
    this.edgeTheme = this.env.theme()

    this.objectsGroup = new THREE.Group()
    this.objectsGroup.name = 'Objects'
    threeScene.add(this.objectsGroup)
    this.worldBatches = new WorldBatches(threeScene, this.objectsGroup, this.objectGroups, env.worldBatchMinimum)
    // Every render of the scene comes by here, the print pass's and a
    // picture export's too.
    threeScene.onBeforeRender = () => this.worldBatches.sync()

    this.instancesGroup = new THREE.Group()
    this.instancesGroup.name = 'Instances'
    threeScene.add(this.instancesGroup)

    this.sketchGroup = new THREE.Group()
    this.sketchGroup.name = 'Sketch'
    threeScene.add(this.sketchGroup)

    this.sectionGroup = new THREE.Group()
    this.sectionGroup.name = 'Section'
    threeScene.add(this.sectionGroup)

    this.sectionCutGroup = new THREE.Group()
    this.sectionCutGroup.name = 'SectionCut'
    threeScene.add(this.sectionCutGroup)

    this.guidesGroup = new THREE.Group()
    this.guidesGroup.name = 'Guides'
    threeScene.add(this.guidesGroup)

    this.annotationsGroup = new THREE.Group()
    this.annotationsGroup.name = 'Annotations'
    threeScene.add(this.annotationsGroup)

    this.hoverGroup = new THREE.Group()
    this.hoverGroup.name = 'Hover'
    threeScene.add(this.hoverGroup)
  }

  // ── Reflective materials ─────────────────────────────────────────────────

  private realisticMaterials = false
  private reflectionStrength = 1
  private reflectionUnavailableLogged = false
  /** A mode change or palette sync that arrived while a print pass was open,
   *  to be applied by `endPrintPass` (which would otherwise put disposed
   *  materials back). */
  private refreshAfterPrint = false
  private syncAfterPrint = false
  /** Whether `refresh()` has run: until it has, there are no faces to rebuild. */
  private built = false

  /** Draw materials that have physically based properties with the standard
   *  shader and the host's reflection environment, or (off) draw every face
   *  with Phong. A change rebuilds through `refresh()`. */
  setRealisticMaterials(on: boolean): void {
    if (on === this.realisticMaterials) return
    this.realisticMaterials = on
    if (this.printPassUndo !== null) this.refreshAfterPrint = true
    else if (this.built) this.refresh()
  }

  /** How strongly reflective materials reflect the environment (1 = as is). */
  setReflectionStrength(strength: number): void {
    this.reflectionStrength = strength
    this._applyReflectionStrength()
  }

  private _applyReflectionStrength(): void {
    this._forEachSolidMaterial((m) => {
      if (m.userData.kind === 'standard') (m as THREE.MeshStandardMaterial).envMapIntensity = this.reflectionStrength
    })
  }

  /** The environment to build a material with these properties with, or null
   *  when it is to be drawn with Phong. */
  private _reflectionFor(info: ViewerMaterialJs | undefined): THREE.Texture | null {
    if (!this.realisticMaterials || info === undefined || !info.has_pbr()) return null
    const environment = this.env.reflectionEnvironment()
    if (environment === null && !this.reflectionUnavailableLogged) {
      this.reflectionUnavailableLogged = true
      // oxlint-disable-next-line lingui/no-unlocalized-strings -- diagnostic log
      console.warn('No reflection environment; realistic materials draw as if off')
    }
    return environment
  }

  /** Rebuild all object geometry from the WASM scene. Returns watertight map. */
  refresh(): Map<bigint, boolean> {
    bumpPickDocumentGeneration()
    this.built = true
    const ids = this.wasmScene.object_ids()

    // Determine which object IDs are new, existing, or removed
    const newIds = new Set<bigint>(ids)
    const existingIds = new Set(this.objectGroups.keys())

    // Remove stale objects
    for (const oldId of existingIds) {
      if (!newIds.has(oldId)) {
        this._removeObjectGroup(oldId)
      }
    }

    // Add or update each object
    for (let i = 0; i < ids.length; i++) {
      const id = ids[i]
      this._refreshObject(id)
    }

    // Also rebuild instance geometry (component defs share BufferGeometry
    // from the member cache, so we invalidate and rebuild after any mutation).
    this.refreshInstances()

    // Rebuilt objects start opaque; re-apply the isolation fade.
    this._applyIsolation()
    // Re-apply hidden visibility (groups are rebuilt by refresh).
    this._applyHidden()

    // A rebuilt object may have moved or lost its imprints — re-derive
    // the selected-imprint overlay from the live features.
    this._rebuildImprintHighlight()
    return new Map(this.watertightMap)
  }

  /**
   * Targeted (incremental) refresh: rebuild only the geometry a mutation
   * actually touched, leaving every other group's GPU buffers alone. On a
   * large document (hundreds of objects, thousands of instances) the full
   * `refresh()` re-clones every mesh across the wasm boundary and re-uploads
   * every GPU buffer for ANY document change — this path makes a single-object
   * edit O(touched) instead.
   *
   * `touched` carries the ids the caller knows about (see `RefreshTouched`).
   * Creations and deletions the caller cannot enumerate (a through-cut
   * yielding two objects, an Option-copy, a boolean consuming its operands)
   * are caught by diffing live wasm ids against the rendered groups — new ids
   * are built, stale ids removed, and only touched survivors are rebuilt.
   *
   * A touched **definition member** id (or a touched component id) drops the
   * shared member-geometry cache entry and rebuilds that member's instanced
   * batches (plus any materialized placement drawing it), so def edits
   * (push_pull_in_component, painting instanced geometry) propagate to all
   * instances — mirroring how the kernel's own reconcile lands every
   * placement in `instances_touched` on a def edit. A touched **instance** id
   * with an unchanged bucket is the fast path: an in-place matrix write into
   * its batch slots, no geometry re-pull, no GPU buffer rebuild.
   *
   * Callers with no touched-set (load/import/undo/redo/structural ops) must
   * keep using the full `refresh()`.
   *
   * Returns the (full) watertight map, like `refresh()`.
   */
  refreshTouched(touched: RefreshTouched): Map<bigint, boolean> {
    bumpPickDocumentGeneration()
    const touchedObjects = touched.objectIds ?? []
    const touchedInstances = touched.instanceIds ?? []
    const touchedComponents = touched.componentIds ?? []

    // ---- objects: diff live ids against rendered groups.
    const liveIds = new Set<bigint>(this.wasmScene.object_ids())
    for (const oldId of [...this.objectGroups.keys()]) {
      if (!liveIds.has(oldId)) {
        this._removeObjectGroup(oldId)
      }
    }
    const rebuiltObjects = new Set<bigint>()
    for (const id of liveIds) {
      if (!this.objectGroups.has(id)) {
        this._refreshObject(id)
        rebuiltObjects.add(id)
      }
    }
    for (const id of touchedObjects) {
      if (liveIds.has(id) && !rebuiltObjects.has(id)) {
        this._refreshObject(id)
        rebuiltObjects.add(id)
      }
    }

    // ---- shared definition geometry: a touched id that is cached as a def
    // member (or any member of a touched component) is stale — drop it so the
    // batch rebuilds below re-pull it from the kernel.
    const dirtyMembers = new Set<bigint>()
    for (const id of touchedObjects) {
      if (this.memberGeometryCache.has(id)) {
        this.memberGeometryCache.delete(id)
        dirtyMembers.add(id)
      }
    }
    for (const cid of touchedComponents) {
      for (const mid of this.wasmScene.component_member_objects?.(cid) ?? []) {
        this.memberGeometryCache.delete(mid)
        dirtyMembers.add(mid)
      }
    }

    // A commit ends any transform preview — restore preview-only
    // materializations to their batch (in _syncMaterialized below).
    this.previewMaterialized.clear()

    // ---- instances: id-set diff, then per-touched-instance pose fast path.
    // Batch membership changes (instance added/removed, def/member change,
    // reflectedness flip, dirty member geometry) rebuild the affected member
    // batches; a plain pose change is an in-place matrix write.
    const liveInstanceIds = new Set<bigint>(this.wasmScene.instance_ids())
    const membersToRebuild = new Set<bigint>(dirtyMembers)
    for (const oldId of [...this.instanceRecords.keys()]) {
      if (!liveInstanceIds.has(oldId)) {
        const rec = this.instanceRecords.get(oldId)
        if (rec !== undefined) {
          for (const m of rec.memberIds) membersToRebuild.add(m)
        }
        this._removeInstance(oldId)
      }
    }
    const addedInstances = new Set<bigint>()
    for (const iid of liveInstanceIds) {
      if (!this.instanceRecords.has(iid)) {
        const rec = this._pullInstanceRecord(iid)
        if (rec !== undefined) {
          for (const m of rec.memberIds) membersToRebuild.add(m)
        }
        addedInstances.add(iid)
      }
    }
    // A definition can gain (or lose) a member without any instance moving
    // or the live instance-id set changing at all — an in-instance birth op
    // (`follow_me_around_face_in_instance`, `extrude_region_in_instance`)
    // reports only the new member's own object id, not the instance/
    // component that owns it, so the caller cannot always populate
    // `componentIds`/`instanceIds`. Detect it generically instead: a touched
    // object that is neither a live world object nor present in any
    // currently cached instance's `memberIds` must be a definition member
    // the renderer has not resolved membership for yet. Every known
    // instance's record predates the change, so recheck them all here —
    // cheap (pose + member-id-array pulls, no geometry) — exactly like an
    // explicitly touched instance below; otherwise `_rebuildMemberBatches`
    // finds no placements for the brand-new id and silently no-ops (the new
    // member commits, undoes, and selects fine, but never draws).
    const touchedComponentSet = new Set(touchedComponents)
    const unresolvedMemberIds = touchedObjects.filter(
      (id) =>
        !liveIds.has(id) &&
        ![...this.instanceRecords.values()].some((r) => r.memberIds.includes(id)),
    )
    const recheckInstances = new Set<bigint>(touchedInstances)
    // Live sibling placements (ARCHITECTURE.md 2.11): with a component
    // session open, every other placement of the on-loan definition draws
    // the session's world objects through its own pose, so a session commit
    // that creates or deletes a world object changes those placements'
    // member lists even though the caller's touched set names only the
    // object. Re-pull them on every targeted refresh — a handful of
    // instances, pose + member-id pulls, no geometry; a touched session
    // object that is already a cached member took the `dirtyMembers` path
    // above and rebuilds its batches like any definition edit.
    for (const iid of this.wasmScene.session_placements?.() ?? []) recheckInstances.add(iid)
    if (touchedComponentSet.size > 0 || unresolvedMemberIds.length > 0) {
      for (const [iid, rec] of this.instanceRecords) {
        if (unresolvedMemberIds.length > 0 || touchedComponentSet.has(rec.componentId)) {
          recheckInstances.add(iid)
        }
      }
    }
    for (const iid of recheckInstances) {
      if (addedInstances.has(iid)) continue
      const prev = this.instanceRecords.get(iid)
      if (prev === undefined) continue
      const next = this._pullInstanceRecord(iid)
      if (next === undefined) {
        for (const m of prev.memberIds) membersToRebuild.add(m)
        this._removeInstance(iid)
        continue
      }
      // Diff the placements per member by BATCH KEY multiset (member ×
      // bucket, counts included): a member whose key counts differ gained,
      // lost, or re-bucketed a placement — its batches resize or move and
      // take the slow (rebuild) path. Every OTHER member of this instance
      // keeps its slots and takes the fast in-place write below. Counting
      // rather than comparing the full sequence matters for live sibling
      // placements (ARCHITECTURE.md 2.11): a solid created inside a
      // session adds ONE placement to every sibling, and rebuilding every
      // member of every sibling for that was a per-commit hitch on a large
      // component with many copies. Local pose is deliberately NOT part of
      // the comparison: a nested def edit that only moves a placement is
      // exactly what the fast path is for, since it re-composes
      // `rec.matrix × placement.localMatrix` from the FRESH placement. A
      // bucket flip (reflected/orthogonal, derived from the COMPOSED pose)
      // shows up as a key count change on both the old and the new key.
      if (next.componentId !== prev.componentId) {
        for (const m of prev.memberIds) membersToRebuild.add(m)
        for (const m of next.memberIds) membersToRebuild.add(m)
        continue
      }
      const keyCounts = (placements: Placement[]): Map<string, number> => {
        const counts = new Map<string, number>()
        for (const p of placements) {
          const key = this._batchKeyFor(p.memberId, p) ?? `${p.memberId}|?`
          counts.set(key, (counts.get(key) ?? 0) + 1)
        }
        return counts
      }
      const prevCounts = keyCounts(prev.placements)
      const nextCounts = keyCounts(next.placements)
      const memberOfKey = (key: string): bigint => BigInt(key.slice(0, key.indexOf('|')))
      for (const [key, n] of prevCounts) {
        if (nextCounts.get(key) !== n) membersToRebuild.add(memberOfKey(key))
      }
      for (const [key, n] of nextCounts) {
        if (prevCounts.get(key) !== n) membersToRebuild.add(memberOfKey(key))
      }
      // Fast path: write the slot matrix of every placement whose member is
      // NOT being rebuilt this pass. `occurrence` tracks each (member,
      // bucket) BATCH KEY's ordinal within `next.placements` — not just the
      // member id — so a repeated member maps positionally onto `slotOf`'s
      // per-instance slot list (built in the same encounter order by
      // `_rebuildMemberBatches`/`_buildBatch`) even when its placements now
      // land in DIFFERENT buckets and so belong to independent slot
      // sequences (a member not in `membersToRebuild` has exactly the same
      // key counts as before, so its slot list is still the right length).
      const occurrence = new Map<string, number>()
      for (const placement of next.placements) {
        const m = placement.memberId
        const key = this._batchKeyFor(m, placement)
        if (key === undefined) continue // member geometry not cached — no batch to write into either way
        const occ = occurrence.get(key) ?? 0
        occurrence.set(key, occ + 1)
        if (membersToRebuild.has(m)) continue // rebuilt below anyway
        const batch = this.batches.get(key)
        const slot = batch?.slotOf.get(iid)?.[occ]
        if (batch !== undefined && slot !== undefined) {
          this._writeSlot(batch, slot, next, placement)
        }
      }
      // A materialized placement follows the new pose too.
      const g = this.instanceGroups.get(iid)
      if (g !== undefined) {
        g.group.matrix.copy(next.matrix)
        g.group.matrixWorldNeedsUpdate = true
      }
    }
    for (const m of membersToRebuild) {
      this._rebuildMemberBatches(m)
    }
    // Materialized placements drawing a rebuilt member re-pull from the
    // (refilled) shared cache — mirrors the kernel landing every placement in
    // instances_touched on a def edit.
    if (membersToRebuild.size > 0) {
      for (const iid of [...this.instanceGroups.keys()]) {
        const rec = this.instanceRecords.get(iid)
        if (rec !== undefined && rec.memberIds.some((m) => membersToRebuild.has(m))) {
          this._materialize(iid)
        }
      }
    }
    // `_syncMaterialized` (above) reasserts the active section clip onto
    // every solid material — including the object materials rebuilt earlier
    // in this method — so no separate reassert is needed here.
    this._syncMaterialized()

    // Definition-owned sketches ride instance pose exactly like member
    // objects (component-edit-parity.md Finding 1) — an instance
    // transform/pose change, membership change, or component edit can move
    // or add/remove them, so refresh here too. Cheap: sketch geometry is
    // lightweight next to mesh batches, and a full rebuild sidesteps a
    // second incremental-diff to get subtly wrong.
    this._refreshDefSketches()

    // Rebuilt groups start opaque/visible; re-apply isolation + hidden state
    // (cheap CPU-side property writes — no wasm calls, no GPU uploads).
    this._applyIsolation()
    this._applyHidden()
    // Geometry may have changed (touched/added/removed objects and
    // instances) — re-size the section widget to match (D1 staleness fix).
    // Placed AFTER `_applyHidden` so the coverage walk sees the final,
    // hidden-state-consistent visibility rather than the rebuilt groups'
    // momentary all-visible default.
    this._resizeSectionWidget()

    // A rebuilt object may have moved or lost its imprints — re-derive
    // the selected-imprint overlay from the live features.
    this._rebuildImprintHighlight()
    return new Map(this.watertightMap)
  }

  /**
   * Rebuild all instance batches from instance_ids(). Call after any mutation
   * that may add/remove instances or change definition geometry.
   *
   * Invalidates the member geometry cache so shared member arrays are
   * re-pulled from the kernel (which has invalidated its tessellation cache on
   * mutation), then re-builds every (member, bucket) batch from scratch and
   * re-materializes the placements that need per-instance state.
   */
  refreshInstances(): void {
    // Invalidate the shared member geometry cache — definition may have changed.
    this.memberGeometryCache.clear()
    this._disposeAllBatches()
    for (const id of [...this.instanceGroups.keys()]) {
      this._disposeMaterializedGroup(id)
    }
    this.instanceRecords.clear()
    // A full rebuild only happens on commit points — any preview is over.
    this.previewMaterialized.clear()

    const instanceIds = this.wasmScene.instance_ids()
    const members = new Set<bigint>()
    for (let i = 0; i < instanceIds.length; i++) {
      const rec = this._pullInstanceRecord(instanceIds[i])
      if (rec !== undefined) {
        for (const m of rec.memberIds) members.add(m)
      }
    }
    for (const m of members) {
      this._rebuildMemberBatches(m)
    }

    // Definition-owned sketches ride instance pose exactly like member
    // objects — rebuild before the isolation passes below so the freshly
    // built groups pick up the current fade in the same pass (component-
    // edit-parity.md Finding 1).
    this._refreshDefSketches()

    // Selected / isolation-lit placements come back out of their batches.
    // `_syncMaterialized` reasserts the active section clip onto every solid
    // material (the batches rebuilt just above included), so no separate
    // reassert is needed here.
    this._syncMaterialized()
    this._applyInstanceIsolation()
    this._applySketchIsolation()
    // Re-apply hidden visibility for materialized groups (batched placements
    // read hiddenInstanceIds during the slot writes above) and for the
    // def-sketch groups `_refreshDefSketches` just rebuilt above (delta-review
    // finding: a rebuilt DefSketch group starts visible regardless of its
    // instance's hidden state, mirroring the instanceGroups reassertion here).
    for (const [id, g] of this.instanceGroups) {
      g.group.visible = this._instanceDrawn(id)
    }
    this._writeDefDrawingState()
    // Instance geometry/membership may have changed — re-size the section
    // widget to match (D1 staleness fix), after hidden visibility above is
    // in its final state. `refresh()` picks this up for free since it calls
    // `refreshInstances()`; a caller invoking this method standalone (e.g.
    // after a def-only edit) still gets a correctly-sized widget without a
    // separate call.
    this._resizeSectionWidget()
  }

  /**
   * Compute the 3×3 determinant of the linear part of a row-major 3×4 pose.
   * Used to detect reflected poses (det < 0) which need winding reversal.
   */
  private _poseDet(pose: Float64Array): number {
    const a = pose[0], b = pose[1], c = pose[2]
    const d = pose[4], e = pose[5], f = pose[6]
    const g = pose[8], h = pose[9], i = pose[10]
    return a * (e * i - f * h) - b * (d * i - f * g) + c * (d * h - e * g)
  }

  /**
   * Whether the linear part of a row-major 3×4 pose has mutually orthogonal
   * columns (rotation × a scale along the axes, uniform or not, possibly
   * mirrored) — the poses whose instanced normal transform is exact, so
   * they keep smooth per-vertex normals in the instanced-batch path (see
   * `BucketTag`); a sheared pose does not. The tolerance is relative so
   * large scales don't misclassify, and a column of zero length (a
   * flattened pose) counts as sheared.
   */
  private _poseHasOrthogonalColumns(pose: Float64Array): boolean {
    const col = (j: number) => [pose[j], pose[4 + j], pose[8 + j]]
    const dot = (a: number[], b: number[]) => a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
    const c = [col(0), col(1), col(2)]
    const n = c.map((v) => Math.sqrt(dot(v, v)))
    const eps = 1e-6
    const scale = Math.max(n[0], n[1], n[2])
    if (scale === 0) return false
    for (let i = 0; i < 3; i++) {
      if (n[i] <= eps * scale) return false
      for (let j = i + 1; j < 3; j++) {
        if (Math.abs(dot(c[i], c[j])) > eps * n[i] * n[j]) return false
      }
    }
    return true
  }

  /**
   * Compose two poses (each already a THREE.Matrix4 built from a row-major
   * 3×4) and return the result as a row-major 3×4 Float64Array — the same
   * layout `instance_pose` hands back, so the composed EFFECTIVE pose can
   * reuse `_poseDet`/`_poseHasOrthogonalColumns` verbatim instead of duplicating
   * that math against THREE's column-major `Matrix4.elements` layout. Used
   * by `_pullInstanceRecord` to derive each placement's `reflected`/
   * `orthogonal` from `outer × local`, not from either factor alone.
   */
  private _composeRowMajorPose(outer: THREE.Matrix4, local: THREE.Matrix4): Float64Array {
    _composeScratch.multiplyMatrices(outer, local)
    const e = _composeScratch.elements // column-major
    return Float64Array.of(
      e[0], e[4], e[8], e[12],
      e[1], e[5], e[9], e[13],
      e[2], e[6], e[10], e[14],
    )
  }

  /** Pull one placement's def/pose/members into its InstanceRecord (creating
   * or overwriting it). Returns undefined (and leaves no record) when the
   * kernel no longer knows the instance. */
  private _pullInstanceRecord(instanceId: bigint): InstanceRecord | undefined {
    const componentId = this.wasmScene.instance_def(instanceId)
    if (componentId === undefined) return undefined
    const pose = this.wasmScene.instance_pose(instanceId)
    if (pose === undefined) return undefined
    // THREE Matrix4 is column-major; set() takes row-major. Built BEFORE the
    // placements loop below — each placement's bucket flags are derived from
    // this OUTER matrix composed with its own local pose (see `Placement`).
    const matrix = new THREE.Matrix4().set(
      pose[0], pose[1], pose[2],  pose[3],
      pose[4], pose[5], pose[6],  pose[7],
      pose[8], pose[9], pose[10], pose[11],
      0,       0,       0,        1,
    )
    // Expanded leaf placements: nested member instances composed, member
    // groups descended (for a flat definition this is exactly
    // `component_member_objects` with identity local poses — the module
    // doc's flat/nested parity guarantee). `local` is parallel, 12 floats
    // (row-major 3×4) per entry.
    const expandedMembers = this.wasmScene.instance_expanded_members(instanceId)
    const expandedLocalPoses = this.wasmScene.instance_expanded_local_poses(instanceId)
    const shown = this._placementsShown(instanceId, expandedMembers.length)
    // The material each placement inherits (the instance's own, else a
    // nested placement's on the way in), parallel to the members.
    const inherited = this.wasmScene.instance_expanded_inherited(instanceId)
    const placements: Placement[] = []
    for (let i = 0; i < expandedMembers.length; i++) {
      const base = i * 12
      // THREE Matrix4 is column-major; set() takes row-major.
      const localMatrix = new THREE.Matrix4().set(
        expandedLocalPoses[base],     expandedLocalPoses[base + 1],  expandedLocalPoses[base + 2],  expandedLocalPoses[base + 3],
        expandedLocalPoses[base + 4], expandedLocalPoses[base + 5],  expandedLocalPoses[base + 6],  expandedLocalPoses[base + 7],
        expandedLocalPoses[base + 8], expandedLocalPoses[base + 9],  expandedLocalPoses[base + 10], expandedLocalPoses[base + 11],
        0,                             0,                             0,                              1,
      )
      // Bucket by the EFFECTIVE (composed) pose, not the outer instance pose
      // alone (review finding): a nested definition's local pose can mirror
      // or shear a placement independently of the outer pose.
      const composed = this._composeRowMajorPose(matrix, localMatrix)
      placements.push({
        memberId: expandedMembers[i],
        localMatrix,
        // Reflected pose: flips face winding (watertight members only — an
        // open shell renders double-sided regardless of reflection).
        reflected: this._poseDet(composed) < 0,
        orthogonal: this._poseHasOrthogonalColumns(composed),
        shown: shown[i],
        inherited: inherited[i] ?? NO_INHERITED,
      })
    }
    const memberIds = [...new Set(placements.map((p) => p.memberId))]
    const rec: InstanceRecord = {
      instanceId,
      componentId,
      placements,
      memberIds,
      matrix,
    }
    this.instanceRecords.set(instanceId, rec)
    return rec
  }

  /** Tessellate one object, or null when the kernel refuses (a face imported
   * from an older file that cannot be drawn, e.g. UnbridgeableHole). The
   * object is then left out instead of crashing selection/rendering, and
   * `onUnrenderable` fires once per renderer (not per frame or per object).
   * Only a typed refusal is swallowed: a wasm trap (`WebAssembly.RuntimeError`)
   * is a kernel stop, not "part left out", and propagates to the crash
   * screen (see `log/kernelStopNote`). */
  private _tryObjectMesh(objectId: bigint): ViewerMeshJs | null {
    return this._tryMesh(() => this.wasmScene.object_mesh(objectId))
  }

  /** `_tryObjectMesh`'s refusal handling around any mesh fetch. */
  private _tryMesh(
    fetch: () => ViewerMeshJs,
  ): ViewerMeshJs | null {
    try {
      return fetch()
    } catch (err) {
      if (err instanceof WebAssembly.RuntimeError) throw err
      if (!this.unrenderableNotified) {
        this.unrenderableNotified = true
        this.onUnrenderable?.()
      }
      return null
    }
  }

  /** Fetch (and cache) one member's typed arrays as drawn under an
   * inherited material — raw data only, not BufferAttributes, to avoid GPU
   * buffer aliasing on dispose. With nothing inherited the member draws
   * exactly its own object mesh, so that common case keeps `object_mesh`. */
  private _getMemberGeometry(memberId: bigint, inherited: bigint): MemberGeometry {
    let variants = this.memberGeometryCache.get(memberId)
    if (variants === undefined) {
      variants = new Map()
      this.memberGeometryCache.set(memberId, variants)
    }
    let cached = variants.get(inherited)
    if (cached === undefined) {
      const mesh = this._tryMesh(() =>
        inherited === NO_INHERITED
          ? this.wasmScene.object_mesh(memberId)
          : this.wasmScene.member_mesh(memberId, inherited),
      )
      if (mesh === null) {
        // Cached (not retried per frame) so the member stays drawn as nothing.
        cached = {
          positions: new Float32Array(0),
          normals: new Float32Array(0),
          indices: new Uint32Array(0),
          colors: new Float32Array(0),
          uvs: new Float32Array(0),
          groupMaterialIds: new BigUint64Array(0),
          groupStarts: new Uint32Array(0),
          groupCounts: new Uint32Array(0),
          groupBacks: new Uint8Array(0),
          edgePositions: new Float32Array(0),
          tangentEdgePositions: new Float32Array(0),
          watertight: true,
        }
        variants.set(inherited, cached)
        return cached
      }
      try {
        cached = {
          positions: mesh.positions(),
          normals: mesh.normals(),
          indices: mesh.indices(),
          // Baked vertex colors are sRGB; convert to linear so the
          // theme-aware light rig lights them correctly (as the object path
          // does), shared across every instanced placement of this member.
          colors: srgbColorsToLinear(mesh.colors()),
          uvs: mesh.uvs(),
          groupMaterialIds: BigUint64Array.from(mesh.group_material_ids()),
          groupStarts: mesh.group_starts(),
          groupCounts: mesh.group_counts(),
          groupBacks: mesh.group_backs(),
          edgePositions: mesh.edge_positions(),
          tangentEdgePositions: mesh.tangent_edge_positions(),
          watertight: mesh.watertight(),
        }
        variants.set(inherited, cached)
      } finally {
        mesh.free()
      }
    }
    return cached
  }

  /** Bucket tag for one (member, placement) pair — see `BucketTag`. */
  private _bucketTag(
    watertight: boolean,
    reflected: boolean,
    orthogonal: boolean,
    backPaint = false,
  ): BucketTag {
    // oxlint-disable-next-line lingui/no-unlocalized-strings -- bucket tag codes are identifiers
    if (!watertight) return reflected && backPaint ? 'R' : 'D'
    // oxlint-disable-next-line lingui/no-unlocalized-strings -- bucket tag codes are identifiers
    if (reflected) return 'B'
    // oxlint-disable-next-line lingui/no-unlocalized-strings -- bucket tag codes are identifiers
    return orthogonal ? 'F' : 'G'
  }

  /** Batch key for one member as rendered by one specific placement of it, or
   * undefined when the member's geometry has not been pulled (no batch can
   * exist either). The bucket is a property of the PLACEMENT (its composed
   * pose — see `Placement`), not of the owning instance as a whole: a
   * repeated member can straddle two different buckets under one instance. */
  private _batchKeyFor(memberId: bigint, placement: Placement): string | undefined {
    const cached = this.memberGeometryCache.get(memberId)?.get(placement.inherited)
    if (cached === undefined) return undefined
    return `${memberId}|${this._bucketTag(cached.watertight, placement.reflected, placement.orthogonal, hasBackPaint(cached))}|${placement.inherited}`
  }

  /** Dispose and rebuild every batch of one definition member from the current
   * instance records (grouped by side bucket). A member can be placed more
   * than once by the same instance (a nested definition placing the same
   * leaf N times), so this collects every (instanceRecord, placementIndex)
   * pair whose placement's memberId matches — not just every instance that
   * places the member at all — and each pair gets its own batch slot. */
  private _rebuildMemberBatches(memberId: bigint): void {
    for (const [key, batch] of [...this.batches]) {
      if (batch.memberId === memberId) this._disposeBatch(key)
    }
    const entries: { rec: InstanceRecord; placementIndex: number }[] = []
    for (const rec of this.instanceRecords.values()) {
      rec.placements.forEach((p, placementIndex) => {
        if (p.memberId === memberId) entries.push({ rec, placementIndex })
      })
    }
    if (entries.length === 0) return

    // One batch per (bucket, inherited material): placements of the member
    // under differently painted instances draw different meshes.
    const byKey = new Map<
      string,
      { tag: BucketTag; inherited: bigint; cached: MemberGeometry; es: { rec: InstanceRecord; placementIndex: number }[] }
    >()
    for (const e of entries) {
      const placement = e.rec.placements[e.placementIndex]
      const cached = this._getMemberGeometry(memberId, placement.inherited)
      const tag = this._bucketTag(cached.watertight, placement.reflected, placement.orthogonal, hasBackPaint(cached))
      const key = `${tag}|${placement.inherited}`
      const group = byKey.get(key)
      if (group === undefined) byKey.set(key, { tag, inherited: placement.inherited, cached, es: [e] })
      else group.es.push(e)
    }
    // Drop cached variants no placement draws any more (a placement
    // repainted away from them).
    const variants = this.memberGeometryCache.get(memberId)
    if (variants !== undefined) {
      const used = new Set([...byKey.values()].map((g) => g.inherited))
      for (const inh of [...variants.keys()]) {
        if (!used.has(inh)) variants.delete(inh)
      }
    }
    for (const { tag, inherited, cached, es } of byKey.values()) {
      this._buildBatch(memberId, tag, inherited, es, cached)
    }
  }

  /** Build one (member, bucket) batch: an InstancedMesh for faces and an
   * instanced-edge LineSegments, with one slot per (instance, placement)
   * entry — `entries[i]` is slot `i`. */
  private _buildBatch(
    memberId: bigint,
    tag: BucketTag,
    inherited: bigint,
    entries: { rec: InstanceRecord; placementIndex: number }[],
    cached: MemberGeometry,
  ): void {
    const side =
      tag === 'F' || tag === 'G' ? THREE.FrontSide : tag === 'B' ? THREE.BackSide : THREE.DoubleSide
    // Only the 'F' bucket may consume the tessellator's per-vertex normals;
    // every other bucket shades flat (see `BucketTag` for the shader-level
    // reasons: non-inverse-transpose instance normal transforms and the
    // FLIP_SIDED / DOUBLE_SIDED sign flips disagree with attribute normals).
    const flatShading = tag !== 'F'

    // Fresh BufferAttribute wrappers over the shared TypedArrays — the batch
    // owns these GPU buffers, so disposing it cannot free another batch's.
    const faceGeo = new THREE.BufferGeometry()
    faceGeo.setAttribute('position', new THREE.BufferAttribute(cached.positions, 3))
    faceGeo.setAttribute('normal', new THREE.BufferAttribute(cached.normals, 3))
    faceGeo.setAttribute('color', new THREE.BufferAttribute(cached.colors, 3))
    faceGeo.setAttribute('uv', new THREE.BufferAttribute(cached.uvs, 2))
    faceGeo.setIndex(new THREE.BufferAttribute(cached.indices, 1))

    const materials = this._buildMaterialArray(
      cached.groupMaterialIds,
      cached.groupStarts,
      cached.groupCounts,
      faceGeo,
      side,
      flatShading,
      cached.groupBacks,
      tag === 'R' ? THREE.BackSide : undefined,
    )
    const mesh = new THREE.InstancedMesh(faceGeo, materials, entries.length)
    mesh.name = `InstanceBatch_${memberId}_${tag}_${inherited}`
    mesh.instanceMatrix.setUsage(THREE.DynamicDrawUsage)

    const edgeGeo = new THREE.InstancedBufferGeometry()
    edgeGeo.setAttribute('position', new THREE.BufferAttribute(cached.edgePositions, 3))
    edgeGeo.instanceCount = entries.length
    const mkRow = () => {
      const attr = new THREE.InstancedBufferAttribute(new Float32Array(entries.length * 4), 4)
      attr.setUsage(THREE.DynamicDrawUsage)
      return attr
    }
    const edgeRows: MemberBatch['edgeRows'] = [mkRow(), mkRow(), mkRow()]
    edgeGeo.setAttribute('imRow0', edgeRows[0])
    edgeGeo.setAttribute('imRow1', edgeRows[1])
    edgeGeo.setAttribute('imRow2', edgeRows[2])
    const edges = new THREE.LineSegments(edgeGeo, this._makeInstancedEdgeMaterial())
    edges.name = `InstanceBatchEdges_${memberId}_${tag}_${inherited}`
    // The base geometry's bounding sphere ignores the per-instance transforms
    // applied in the shader, so frustum culling would drop visible edges.
    edges.frustumCulled = false
    // The edge positions are the member's DEFINITION-space soup — the real
    // poses live only in the imRow0..2 instanced attributes the vertex shader
    // applies. Anything that reads geometry bounds (Box3.expandByObject in
    // zoom-extents / standard views treats a plain LineSegments as
    // geometry.boundingBox) would therefore frame a phantom region at the
    // definition origin. The sibling face InstancedMesh for this bucket
    // already computes exactly the true instance-aware bounds, so delegate
    // both bounds to it; computing lazily here (instead of copying eagerly on
    // every slot write) keeps pose writes O(1). `_writeSlot` invalidates the
    // mesh and edge bounds together, so every write path (build, pose fast
    // path, materialize/restore, hide/unhide) stays consistent.
    edgeGeo.computeBoundingBox = () => {
      if (mesh.boundingBox === null) mesh.computeBoundingBox()
      edgeGeo.boundingBox = (edgeGeo.boundingBox ?? new THREE.Box3()).copy(
        mesh.boundingBox as THREE.Box3,
      )
    }
    edgeGeo.computeBoundingSphere = () => {
      if (mesh.boundingSphere === null) mesh.computeBoundingSphere()
      edgeGeo.boundingSphere = (edgeGeo.boundingSphere ?? new THREE.Sphere()).copy(
        mesh.boundingSphere as THREE.Sphere,
      )
    }

    let tangent: THREE.LineSegments | null = null
    if (cached.tangentEdgePositions.length > 0) {
      const tGeo = new THREE.InstancedBufferGeometry()
      tGeo.setAttribute('position', new THREE.BufferAttribute(cached.tangentEdgePositions, 3))
      tGeo.instanceCount = entries.length
      tGeo.setAttribute('imRow0', edgeRows[0])
      tGeo.setAttribute('imRow1', edgeRows[1])
      tGeo.setAttribute('imRow2', edgeRows[2])
      tGeo.computeBoundingBox = () => {
        if (mesh.boundingBox === null) mesh.computeBoundingBox()
        tGeo.boundingBox = (tGeo.boundingBox ?? new THREE.Box3()).copy(mesh.boundingBox as THREE.Box3)
      }
      tGeo.computeBoundingSphere = () => {
        if (mesh.boundingSphere === null) mesh.computeBoundingSphere()
        tGeo.boundingSphere = (tGeo.boundingSphere ?? new THREE.Sphere()).copy(mesh.boundingSphere as THREE.Sphere)
      }
      const tMat = this._makeInstancedEdgeMaterial()
      tMat.transparent = true
      tMat.opacity = TANGENT_EDGE_OPACITY
      tangent = new THREE.LineSegments(tGeo, tMat)
      tangent.name = `InstanceBatchTangentEdges_${memberId}_${tag}`
      tangent.frustumCulled = false
      tangent.visible = this.tangentEdgesVisible
    }

    const slotOf = new Map<bigint, number[]>()
    entries.forEach((e, i) => {
      const arr = slotOf.get(e.rec.instanceId)
      if (arr === undefined) slotOf.set(e.rec.instanceId, [i])
      else arr.push(i)
    })
    const batch: MemberBatch = {
      memberId,
      side,
      mesh,
      edges,
      tangent,
      edgeRows,
      slots: entries.map((e) => ({ instanceId: e.rec.instanceId, placementIndex: e.placementIndex })),
      slotOf,
      suppressedSlots: new Set(),
    }
    // Instance-aware bounds over LIVE slots only. three's stock
    // InstancedMesh bounds union every slot, and a degenerate slot still
    // contributes its translation point — a far-away hidden placement (real
    // models carry strays hundreds of metres out) would inflate zoom-extents
    // until the camera re-frames past its own far plane and the viewport
    // blanks. A suppressed placement's true bounds are the materialized
    // Group's (selection/preview) or nothing at all (hidden).
    const geoBounds = { box: null as THREE.Box3 | null, sphere: null as THREE.Sphere | null }
    mesh.computeBoundingBox = () => {
      if (geoBounds.box === null) {
        if (faceGeo.boundingBox === null) faceGeo.computeBoundingBox()
        geoBounds.box = faceGeo.boundingBox as THREE.Box3
      }
      const box = (mesh.boundingBox ??= new THREE.Box3())
      box.makeEmpty()
      for (let i = 0; i < mesh.count; i++) {
        if (batch.suppressedSlots.has(i)) continue
        mesh.getMatrixAt(i, _slotMatrix)
        box.union(_boundsBox.copy(geoBounds.box).applyMatrix4(_slotMatrix))
      }
    }
    mesh.computeBoundingSphere = () => {
      if (geoBounds.sphere === null) {
        if (faceGeo.boundingSphere === null) faceGeo.computeBoundingSphere()
        geoBounds.sphere = faceGeo.boundingSphere as THREE.Sphere
      }
      const sphere = (mesh.boundingSphere ??= new THREE.Sphere())
      sphere.makeEmpty()
      for (let i = 0; i < mesh.count; i++) {
        if (batch.suppressedSlots.has(i)) continue
        mesh.getMatrixAt(i, _slotMatrix)
        sphere.union(_boundsSphere.copy(geoBounds.sphere).applyMatrix4(_slotMatrix))
      }
    }
    entries.forEach((e, i) => this._writeSlot(batch, i, e.rec, e.rec.placements[e.placementIndex]))

    this.instancesGroup.add(mesh)
    this.instancesGroup.add(edges)
    if (tangent !== null) this.instancesGroup.add(tangent)
    this.batches.set(`${memberId}|${tag}|${inherited}`, batch)
  }

  /**
   * LineBasicMaterial patched (onBeforeCompile) to transform each vertex by a
   * per-instance 3×4 pose carried in the imRow0..2 instanced attributes —
   * three.js has no instanced LineSegments, so the batch edge soup instances
   * in the vertex shader. `customProgramCacheKey` keeps the patched program
   * from colliding with the stock line program in the shader cache.
   */
  private _makeTangentEdgeMaterial(): THREE.LineBasicMaterial {
    return new THREE.LineBasicMaterial({ color: EDGE_COLOR, transparent: true, opacity: TANGENT_EDGE_OPACITY })
  }

  private _makeCageMaterial(): THREE.LineBasicMaterial {
    return new THREE.LineBasicMaterial({ color: CAGE_COLOR, transparent: true, opacity: CAGE_OPACITY, depthTest: false })
  }

  /** Show/hide the cage wire of Smooth objects (drawn whenever the active
   *  tool is not Select, so the shape you are editing stays in view). */
  setCageOverlay(visible: boolean): void {
    this.cageOverlayVisible = visible
    for (const g of this.objectGroups.values()) {
      if (g.cageLines != null) g.cageLines.visible = visible
    }
  }

  /** Test hook: how many Smooth objects have a cage, and how many draw it. */
  getCageOverlayInfo(): { objects: number; visible: number } {
    let objects = 0
    let visible = 0
    for (const g of this.objectGroups.values()) {
      if (g.cageLines == null) continue
      objects += 1
      if (g.cageLines.visible && g.group.visible) visible += 1
    }
    return { objects, visible }
  }

  /** Show/hide the thin tangent-edge lines (View ▸ Tangent Edges). */
  setTangentEdgesVisible(visible: boolean): void {
    this.tangentEdgesVisible = visible
    this.worldBatches.touchAll()
    for (const g of this.objectGroups.values()) {
      if (g.tangentLines !== null) g.tangentLines.visible = visible
    }
    for (const g of this.instanceGroups.values()) {
      g.tangentLines.forEach((l, i) => {
        if (l !== null) l.visible = visible && g.edgesLines[i].visible
      })
    }
    for (const b of this.batches.values()) {
      if (b.tangent !== null) b.tangent.visible = visible
    }
  }

  /** Whether the model is large enough to be drawn in merged buffers
   *  (`worldBatches.ts`). Rebuilding all of such a model takes seconds, so
   *  callers name what changed wherever the kernel can tell. */
  isLargeModel(): boolean {
    return this.worldBatches.isActive()
  }

  /** Test hook: what of the world objects is drawn in merged buffers. */
  getWorldBatchInfo(): ReturnType<WorldBatches['stats']> & { strays: number } {
    return { ...this.worldBatches.stats(), strays: this.worldBatches.strays().length }
  }

  /** Test hook: tangent-edge line counts and visibility (E2E). */
  getTangentEdgeInfo(): { lines: number; visible: number; segments: number } {
    let lines = 0
    let visible = 0
    let segments = 0
    const note = (l: THREE.LineSegments | null): void => {
      if (l === null) return
      lines++
      if (l.visible) visible++
      segments += (l.geometry.getAttribute('position')?.count ?? 0) / 2
    }
    for (const g of this.objectGroups.values()) note(g.tangentLines)
    for (const g of this.instanceGroups.values()) g.tangentLines.forEach(note)
    for (const b of this.batches.values()) note(b.tangent)
    return { lines, visible, segments }
  }

  private _makeInstancedEdgeMaterial(): THREE.LineBasicMaterial {
    const mat = new THREE.LineBasicMaterial({ color: this._edgeColor() })
    mat.onBeforeCompile = (shader) => {
      shader.vertexShader = shader.vertexShader
        .replace(
          '#include <common>',
          '#include <common>\nattribute vec4 imRow0;\nattribute vec4 imRow1;\nattribute vec4 imRow2;',
        )
        .replace(
          '#include <begin_vertex>',
          '#include <begin_vertex>\n\ttransformed = vec3( dot( imRow0, vec4( transformed, 1.0 ) ), dot( imRow1, vec4( transformed, 1.0 ) ), dot( imRow2, vec4( transformed, 1.0 ) ) );',
        )
    }
    mat.customProgramCacheKey = () => 'hew_instanced_edges'
    return mat
  }

  /**
   * Write one batch slot from the placement's current state: the live
   * composed pose (`rec.matrix × placement.localMatrix` — module doc) when
   * the placement draws batched, or a degenerate matrix (linear part
   * zeroed, translation kept) when hidden or materialized. Zero scale
   * collapses every primitive to a point, which rasterizes nothing; bounds
   * skip suppressed slots entirely (see the overrides in `_buildBatch`), so
   * the kept translation never leaks into zoom-extents or culling volumes.
   */
  private _writeSlot(batch: MemberBatch, slot: number, rec: InstanceRecord, placement: Placement): void {
    const suppressed =
      !placement.shown || this.hiddenInstanceIds.has(rec.instanceId) || this.instanceGroups.has(rec.instanceId)
    _slotMatrix.multiplyMatrices(rec.matrix, placement.localMatrix)
    if (suppressed) {
      batch.suppressedSlots.add(slot)
      const e = _slotMatrix.elements
      _slotMatrix.set(
        0, 0, 0, e[12],
        0, 0, 0, e[13],
        0, 0, 0, e[14],
        0, 0, 0, 1,
      )
    } else {
      batch.suppressedSlots.delete(slot)
    }
    batch.mesh.setMatrixAt(slot, _slotMatrix)
    const s = _slotMatrix.elements
    batch.edgeRows[0].setXYZW(slot, s[0], s[4], s[8], s[12])
    batch.edgeRows[1].setXYZW(slot, s[1], s[5], s[9], s[13])
    batch.edgeRows[2].setXYZW(slot, s[2], s[6], s[10], s[14])
    batch.mesh.instanceMatrix.needsUpdate = true
    for (const row of batch.edgeRows) row.needsUpdate = true
    // Invalidate object-level bounds so frustum culling / zoom-extents
    // recompute over the new instance matrices. The edge geometry's bounds
    // mirror the face mesh's (see the delegation in `_buildBatch`), so the
    // two invalidate together — no write path can leave them stale.
    batch.mesh.boundingBox = null
    batch.mesh.boundingSphere = null
    batch.edges.geometry.boundingBox = null
    batch.edges.geometry.boundingSphere = null
    if (batch.tangent !== null) {
      batch.tangent.geometry.boundingBox = null
      batch.tangent.geometry.boundingSphere = null
    }
  }

  /** Re-write every batch slot owned by one instance — every placement of
   * every member it draws (visibility change, materialize/restore). No-op
   * for slots whose batch is gone (rebuild will re-seed them). A batch is
   * per-(member, bucket), so `slotOf.get(instanceId)` within one such batch
   * holds exactly that instance's placements landing in that bucket, in the
   * same order they appear (with repeats) in `rec.placements` — the k-th
   * occurrence of a given batch key maps positionally onto the k-th slot.
   * Grouped by the full batch key (not just member id): a repeated member
   * can straddle two different buckets under one instance (`Placement`'s
   * `reflected`/`orthogonal` are per placement), so its placements belong to
   * INDEPENDENT slot sequences, one per bucket. */
  private _refreshSlots(instanceId: bigint): void {
    const rec = this.instanceRecords.get(instanceId)
    if (rec === undefined) return
    const placementsByKey = new Map<string, Placement[]>()
    for (const p of rec.placements) {
      const key = this._batchKeyFor(p.memberId, p)
      if (key === undefined) continue
      const list = placementsByKey.get(key)
      if (list === undefined) placementsByKey.set(key, [p])
      else list.push(p)
    }
    for (const [key, placements] of placementsByKey) {
      const batch = this.batches.get(key)
      const slots = batch?.slotOf.get(instanceId)
      if (batch === undefined || slots === undefined) continue
      for (let i = 0; i < slots.length && i < placements.length; i++) {
        this._writeSlot(batch, slots[i], rec, placements[i])
      }
    }
  }

  /**
   * Reconcile which placements are materialized: desired = selected ∪
   * isolation-lit ∪ preview-materialized; everything else renders batched.
   * Restoring drops the classic group and un-degenerates the batch slots;
   * materializing zeroes them (slot ownership is kept either way).
   */
  private _syncMaterialized(): void {
    const desired = new Set<bigint>()
    for (const id of this.selectedInstanceIds) {
      if (this.instanceRecords.has(id)) desired.add(id)
    }
    if (
      this.selectedMemberInstance !== null &&
      this.instanceRecords.has(this.selectedMemberInstance)
    ) {
      desired.add(this.selectedMemberInstance)
    }
    if (this.activeLitInstanceSet !== null) {
      for (const id of this.activeLitInstanceSet) {
        if (this.instanceRecords.has(id)) desired.add(id)
      }
    }
    for (const id of [...this.previewMaterialized]) {
      if (this.instanceRecords.has(id)) desired.add(id)
      else this.previewMaterialized.delete(id)
    }
    // The Paint tool's hovered placement is outlined, which needs its own
    // edge materials.
    if (this.hoveredInstance !== null && this.instanceRecords.has(this.hoveredInstance)) {
      desired.add(this.hoveredInstance)
    }
    // Isolation's faded context needs per-instance opacity too.
    if (this.isolationFade !== null) {
      for (const id of this.isolationFade.instances.keys()) {
        if (this.instanceRecords.has(id)) desired.add(id)
      }
    }
    for (const id of [...this.instanceGroups.keys()]) {
      if (!desired.has(id)) this._restoreToBatch(id)
    }
    for (const id of desired) {
      if (!this.instanceGroups.has(id)) this._materialize(id)
    }
    // Any placement just materialized above built fresh face/edge materials
    // (which start UNCLIPPED), so reassert the active section onto them — the
    // one place that covers every path reaching _materialize through
    // reconciliation: setSelectedInstances (instance click-select),
    // setActiveContext (double-click-enter / isolation), refreshInstances,
    // and refreshTouched. `getInstanceGroup` bypasses this reconciliation
    // and reasserts on its own. Cheap CPU-side property writes, no wasm calls.
    this._reassertSectionClip()
    // Unlike the clip reassert above, the widget's SIZE is NOT resynced here:
    // a plain selection/isolation change (the two other callers of this
    // method, `setSelectedInstances` and `setActiveContext`) never touches
    // any group's geometry or visibility, so the visible-scene bounds the
    // widget covers cannot have changed — resizing on every click would be
    // a full scene-AABB walk + widget rebuild for no reason. The geometry-
    // and visibility-changing callers (`refreshTouched`, `refreshInstances`,
    // `setHidden`) call `_resizeSectionWidget()` themselves, right where
    // the bounds actually could have moved (adversarial review finding).
  }

  /** Pull one placement out of its batches into the classic per-instance
   * Group path (`Instance_${id}`), re-applying its per-instance state. */
  private _materialize(instanceId: bigint): void {
    const rec = this.instanceRecords.get(instanceId)
    if (rec === undefined) return
    if (this.instanceGroups.has(instanceId)) {
      this._disposeMaterializedGroup(instanceId)
    }

    const group = new THREE.Group()
    group.name = `Instance_${instanceId}`
    group.matrixAutoUpdate = false
    group.matrix.copy(rec.matrix)
    group.matrixWorldNeedsUpdate = true

    const facesMeshes: THREE.Mesh[] = []
    const edgesLinesList: THREE.LineSegments[] = []
    const tangentLinesList: (THREE.LineSegments | null)[] = []
    const placementMemberIds: bigint[] = []
    rec.placements.forEach((placement, pi) => {
      const memberId = placement.memberId
      const cached = this._getMemberGeometry(memberId, placement.inherited)
      // Open (non-watertight) shells have inward-wound faces on some
      // triangles, so a single-sided material renders them invisible from the
      // "wrong" side; render those double-sided.
      //
      // Watertight members stay FrontSide EVEN FOR A REFLECTED POSE: here the
      // pose rides on `group.matrix` (composed with the placement's own
      // `localMatrix` below), and WebGLRenderer already reverses the
      // front-face winding for any Mesh whose world matrix has a negative
      // determinant. Adding BackSide on top double-flips and renders the
      // solid inside-out (per-face paint vanishes behind the culled faces).
      // Only the BATCH path needs the explicit 'B' (BackSide) bucket — its
      // per-slot poses live in a shader attribute the renderer's determinant
      // check cannot see (see `_bucketTag`).
      const side = cached.watertight ? THREE.FrontSide : THREE.DoubleSide

      // Face mesh — its own BufferAttribute wrappers over the shared
      // TypedArrays, so geometry.dispose() frees only this group's GPU buffers.
      const faceGeo = new THREE.BufferGeometry()
      faceGeo.setAttribute('position', new THREE.BufferAttribute(cached.positions, 3))
      faceGeo.setAttribute('normal', new THREE.BufferAttribute(cached.normals, 3))
      faceGeo.setAttribute('color', new THREE.BufferAttribute(cached.colors, 3))
      faceGeo.setAttribute('uv', new THREE.BufferAttribute(cached.uvs, 2))
      faceGeo.setIndex(new THREE.BufferAttribute(cached.indices, 1))

      const faceMaterials = this._buildMaterialArray(
        cached.groupMaterialIds,
        cached.groupStarts,
        cached.groupCounts,
        faceGeo,
        side,
        false,
        cached.groupBacks,
      )
      const facesMesh = new THREE.Mesh(faceGeo, faceMaterials)
      facesMesh.name = `InstanceFace_${instanceId}_${memberId}_${pi}`
      facesMesh.matrixAutoUpdate = false
      facesMesh.matrix.copy(placement.localMatrix)
      facesMesh.matrixWorldNeedsUpdate = true
      group.add(facesMesh)
      facesMeshes.push(facesMesh)
      placementMemberIds.push(memberId)

      const edgeGeo = new THREE.BufferGeometry()
      edgeGeo.setAttribute('position', new THREE.BufferAttribute(cached.edgePositions, 3))
      const edgeMat = new THREE.LineBasicMaterial({ color: this._edgeColor() })
      const edgesLines = new THREE.LineSegments(edgeGeo, edgeMat)
      edgesLines.name = `InstanceEdge_${instanceId}_${memberId}_${pi}`
      edgesLines.matrixAutoUpdate = false
      edgesLines.matrix.copy(placement.localMatrix)
      edgesLines.matrixWorldNeedsUpdate = true
      group.add(edgesLines)
      edgesLinesList.push(edgesLines)
      facesMesh.visible = placement.shown
      edgesLines.visible = placement.shown
      let tangentLines: THREE.LineSegments | null = null
      if (cached.tangentEdgePositions.length > 0) {
        const tGeo = new THREE.BufferGeometry()
        tGeo.setAttribute('position', new THREE.BufferAttribute(cached.tangentEdgePositions, 3))
        tangentLines = new THREE.LineSegments(tGeo, this._makeTangentEdgeMaterial())
        tangentLines.name = `InstanceTangentEdge_${instanceId}_${memberId}_${pi}`
        tangentLines.matrixAutoUpdate = false
        tangentLines.matrix.copy(placement.localMatrix)
        tangentLines.matrixWorldNeedsUpdate = true
        tangentLines.visible = placement.shown && this.tangentEdgesVisible
        group.add(tangentLines)
      }
      tangentLinesList.push(tangentLines)
    })

    this.instancesGroup.add(group)
    this.instanceGroups.set(instanceId, {
      instanceId,
      memberIds: placementMemberIds,
      group,
      facesMeshes,
      edgesLines: edgesLinesList,
      tangentLines: tangentLinesList,
    })

    // The batch keeps the slot but stops drawing it.
    this._refreshSlots(instanceId)

    // Re-apply the per-instance state that forced materialization.
    if (this.selectedInstanceIds.includes(instanceId)) {
      this._applyInstanceColors(instanceId, true)
    } else if (this.hoveredInstance === instanceId) {
      this._applyInstanceColors(instanceId, false)
    }
    if (this.selectedMemberInstance === instanceId) {
      this._applyInstanceMemberColors(instanceId)
    }
    group.visible = this._instanceDrawn(instanceId)
    const anyContextActive = this.activeLitSet !== null || this.activeLitInstanceSet !== null
    const isLit = this.activeLitInstanceSet !== null && this.activeLitInstanceSet.has(instanceId)
    const dimmed = anyContextActive && !isLit
    const g = this.instanceGroups.get(instanceId)
    if (g !== undefined) {
      this._setInstanceOpacity(g, dimmed ? this._dimOpacity() : 1)
    }
  }

  /** Return a materialized placement to its batch slots. */
  private _restoreToBatch(instanceId: bigint): void {
    this._disposeMaterializedGroup(instanceId)
    this._refreshSlots(instanceId)
  }

  /** Dispose one materialized group's GPU wrappers (selection list untouched —
   * restore-to-batch must not clear a live selection). */
  private _disposeMaterializedGroup(instanceId: bigint): void {
    const g = this.instanceGroups.get(instanceId)
    if (g === undefined) return

    for (const mesh of g.facesMeshes) {
      // Material may be a single material or an array (multi-material mesh).
      const mat = mesh.material
      if (Array.isArray(mat)) {
        for (const m of mat) {
          m.dispose()
        }
      } else {
        ;(mat as THREE.Material).dispose()
      }
      // The geometry references shared TypedArrays; dispose frees only the
      // wrappers' GPU buffers.
      mesh.geometry.dispose()
    }
    for (const lines of g.edgesLines) {
      ;(lines.material as THREE.Material).dispose()
      lines.geometry.dispose()
    }
    for (const lines of g.tangentLines) {
      if (lines === null) continue
      ;(lines.material as THREE.Material).dispose()
      lines.geometry.dispose()
    }

    this.instancesGroup.remove(g.group)
    this.instanceGroups.delete(instanceId)
    // See the matching comment in `_removeObjectGroup`.
    this.fadeTweens.delete(`instance:${instanceId}`)
  }

  /** Drop one placement entirely (kernel no longer has it). The caller
   * rebuilds the member batches that carried its slots. */
  private _removeInstance(instanceId: bigint): void {
    this._disposeMaterializedGroup(instanceId)
    this.instanceRecords.delete(instanceId)
    this.previewMaterialized.delete(instanceId)
    this.selectedInstanceIds = this.selectedInstanceIds.filter((id) => id !== instanceId)
  }

  /** Dispose one batch's GPU resources (geometry, materials, instance
   * attributes). Textures stay in `textureCache`. */
  private _disposeBatch(key: string): void {
    const batch = this.batches.get(key)
    if (batch === undefined) return
    batch.mesh.geometry.dispose()
    const mat = batch.mesh.material
    if (Array.isArray(mat)) {
      for (const m of mat) m.dispose()
    } else {
      ;(mat as THREE.Material).dispose()
    }
    batch.mesh.dispose() // frees the instanceMatrix GPU buffer
    batch.edges.geometry.dispose()
    ;(batch.edges.material as THREE.Material).dispose()
    if (batch.tangent !== null) {
      batch.tangent.geometry.dispose()
      ;(batch.tangent.material as THREE.Material).dispose()
      this.instancesGroup.remove(batch.tangent)
    }
    this.instancesGroup.remove(batch.mesh)
    this.instancesGroup.remove(batch.edges)
    this.batches.delete(key)
  }

  private _disposeAllBatches(): void {
    for (const key of [...this.batches.keys()]) {
      this._disposeBatch(key)
    }
  }

  /**
   * Build the parallel THREE.Material[] for a multi-material mesh.
   *
   * For each group: calls `geometry.addGroup(start, count, i)` and creates a
   * face material (`MeshPhongMaterial`, or `MeshStandardMaterial` for a
   * reflective material in realistic mode; see `FaceMaterial`) with either a solid `vertexColors` (material id ==
   * `u64::MAX` = default) or the palette color (and an image `map` if the
   * material has a texture, cached by material id). For the default group
   * (id == `u64::MAX`) the material uses `vertexColors: true` so the per-vertex
   * colors from the tessellator drive the shading; all other groups also use
   * `vertexColors: true` since the color is baked in already.
   *
   * Materials default to smooth shading (`flatShading` unset) — with the
   * flag on, three.js ignores the `normal` attribute and derives flat
   * normals in the shader, discarding the analytic smooth shading the
   * tessellator emits (the true-curves design stage 4). The kernel's
   * tessellator duplicates vertices per face and, for planar (unattributed)
   * faces, writes the exact face-plane normal at every corner, so planar
   * faces still shade flat from the attribute alone; only attributed curved
   * walls carry varying per-vertex normals and therefore shade smooth.
   * Smooth shading is unconditionally correct for standalone objects and
   * materialized instances (their normals go through the CPU-side
   * `normalMatrix`, a true inverse-transpose for any pose). The
   * instanced-batch path is NOT so lucky — its per-slot poses transform
   * normals in the vertex shader without a per-instance inverse-transpose,
   * and BackSide/DoubleSide sign flips disagree with attribute normals on
   * mirrored slots — so batches pass `flatShading: true` for every bucket
   * except 'F' (see `BucketTag` for the full derivation).
   *
   * Every face material carries `polygonOffset(DEPTH_BIAS.FACE)` — the
   * back rung of the viewport-wide depth-bias ladder (see depthPolicy.ts
   * for the whole ordering: previews, fills, sketch lines, edges, axes,
   * faces). The edge overlay
   * (`LineSegments` over the exact same vertices) is exactly coplanar with
   * the faces, so edge and face fragments land within one depth-buffer
   * quantum of each other and the depth test resolves the tie by rounding
   * noise. That noise is a function of the camera matrices, so the damping
   * tail after an orbit (dozens of repaints at sub-pixel camera deltas)
   * re-resolves it differently every frame — visible as edge shimmer on
   * large models, where a far-away z (near = 0.01) leaves millimetres per
   * depth quantum. Offsetting the fill by one slope unit plus one
   * resolvable depth unit makes the coplanar edge pass deterministically —
   * the coplanar line-over-polygon case glPolygonOffset exists for. It
   * equally settles sketch lines and region fills drawn on a face, which
   * sit in the same plane as that face.
   */
  private _buildMaterialArray(
    groupMaterialIds: BigUint64Array,
    groupStarts: Uint32Array,
    groupCounts: Uint32Array,
    geometry: THREE.BufferGeometry,
    side: THREE.Side = THREE.FrontSide,
    flatShading: boolean = false,
    groupBacks?: Uint8Array,
    backSide?: THREE.Side,
  ): FaceMaterial[] {
    const materials: FaceMaterial[] = []
    const SENTINEL = BigInt('18446744073709551615') // u64::MAX

    for (let i = 0; i < groupMaterialIds.length; i++) {
      const mid = groupMaterialIds[i]
      geometry.addGroup(groupStarts[i], groupCounts[i], i)

      if (mid === SENTINEL) {
        // Default group — use per-vertex colors from tessellator.
        materials.push(
          new THREE.MeshPhongMaterial({
            vertexColors: true,
            flatShading,
            side,
            polygonOffset: true,
            polygonOffsetFactor: DEPTH_BIAS.FACE,
            polygonOffsetUnits: DEPTH_BIAS.FACE,
          }),
        )
        materials[materials.length - 1].userData.kind = 'phong' satisfies FaceKind
      } else {
        const midStr = mid.toString()
        const info = this.wasmScene.material_info(mid)
        let tex: THREE.Texture | undefined = undefined
        if (info !== undefined && info.has_texture()) {
          if (!this.textureCache.has(midStr)) {
            const bytes = this.wasmScene.material_texture_bytes(mid)
            if (bytes !== undefined) {
              // Sniff MIME type from magic bytes: JPEG starts with FF, PNG with 89 50.
              const mime = bytes.length >= 2 && bytes[0] === 0xff && bytes[1] === 0xd8
                ? 'image/jpeg'
                : 'image/png'
              const blob = new Blob([new Uint8Array(bytes)], { type: mime })
              const url = URL.createObjectURL(blob)
              const loader = new THREE.TextureLoader()
              // Revoke the object URL once the image has been decoded.
              const t = loader.load(url, () => {
                URL.revokeObjectURL(url)
                this.env.onTextureLoaded()
              })
              // Image textures are sRGB-encoded; without declaring it three
              // samples them as linear and the output re-encode washes them out.
              t.colorSpace = THREE.SRGBColorSpace
              t.wrapS = THREE.RepeatWrapping
              t.wrapT = THREE.RepeatWrapping
              this.textureCache.set(midStr, t)
            }
          }
          tex = this.textureCache.get(midStr)
        }

        // Palette colors are sRGB bytes; setRGB with an explicit color space
        // converts to linear (the Color(r, g, b) constructor would not).
        const color = info !== undefined
          ? new THREE.Color().setRGB(info.r() / 255, info.g() / 255, info.b() / 255, THREE.SRGBColorSpace)
          : new THREE.Color(FACE_COLOR_DEFAULT)

        // Per-material opacity (glass etc.): alpha < 255 → render transparent.
        // Stored as userData.baseOpacity so isolation dimming multiplies into it
        // instead of clobbering it back to opaque.
        const baseOpacity = info !== undefined ? info.a() / 255 : 1
        // `color`/`map` are only meaningful with a texture — without one this
        // material renders from per-vertex colors instead (`vertexColors`
        // below). Omit both keys entirely rather than passing them as
        // `undefined`: THREE's `Material.setValues()` (which the constructor
        // calls) treats a present key with an `undefined` value as a caller
        // mistake and `console.warn`s for EVERY untextured material — on an
        // import with hundreds of them, that flooded the diagnostic log's
        // 200-line tail and pushed everything else out of it. Passing no key
        // at all leaves the constructor's own default (color white, map
        // null), identical to what the `undefined` value did once
        // `setValues` skipped it — no rendering change, just no warning.
        const params = {
          vertexColors: tex === undefined, // use vertex colors when no texture
          ...(tex !== undefined ? { color, map: tex } : {}),
          flatShading,
          side,
          transparent: baseOpacity < 1,
          opacity: baseOpacity,
          depthWrite: baseOpacity >= 1,
          polygonOffset: true,
          polygonOffsetFactor: DEPTH_BIAS.FACE,
          polygonOffsetUnits: DEPTH_BIAS.FACE,
        }
        const environment = this._reflectionFor(info)
        const m =
          environment === null
            ? new THREE.MeshPhongMaterial(params)
            : new ReflectiveMaterial({
                ...params,
                envMap: environment,
                envMapIntensity: this.reflectionStrength,
              })
        // Before `_applyFaceMat`, which writes `viewFade` on standard ones.
        m.userData.kind = (environment === null ? 'phong' : 'standard') satisfies FaceKind
        m.userData.baseOpacity = baseOpacity
        m.userData.baseColor = m.color.clone()
        this._applyFaceMat(m, 1)
        if (info !== undefined) this._applyPbrLook(m, midStr, info, tex !== undefined)
        // Which palette entry this material renders — the hook that lets
        // `syncPaletteOpacity` re-read live palette state (alpha) in place
        // instead of re-tessellating anything.
        m.userData.materialId = midStr
        materials.push(m)
        info?.free?.()
      }
    }

    // A painted back's group lies on its face, wound the other way: drawn
    // front-side only (the side a reflected batch flips stays flipped) and
    // just in front of the face's own back side, which an open shell's
    // double-sided material also draws.
    materials.forEach((m, i) => {
      if (groupBacks?.[i] !== 1) return
      m.side = backSide ?? (side === THREE.DoubleSide ? THREE.FrontSide : side)
      m.polygonOffsetFactor = DEPTH_BIAS.BACK_PAINT
      m.polygonOffsetUnits = DEPTH_BIAS.BACK_PAINT
    })

    // If palette is empty for some reason, fall back to a single default mat.
    if (materials.length === 0) {
      geometry.addGroup(0, Infinity, 0)
      materials.push(
        new THREE.MeshPhongMaterial({
          color: FACE_COLOR_DEFAULT,
          flatShading,
          side,
          polygonOffset: true,
          polygonOffsetFactor: DEPTH_BIAS.FACE,
          polygonOffsetUnits: DEPTH_BIAS.FACE,
        }),
      )
      materials[0].userData.kind = 'phong' satisfies FaceKind
    }

    // Remember the side each material was given here (watertight/bucket/
    // reflection derived, and a painted back's one side) so
    // `_reassertSectionClip` can restore it when the section plane
    // deactivates — a section forces every solid to DoubleSide while active
    // (DESIGN §3) and must not just leave it there afterward. The painted
    // back's own side matters: `_reassertSectionClip` also runs after every
    // rebuild, and an open shell's back paint restored to the shell's
    // double side would cover the face's front from the front (a black
    // button read white, its back paint drawn over its own front).
    for (const m of materials) {
      m.userData.naturalSide = m.side
    }

    return materials
  }

  /**
   * Shade a face material with its palette entry's metallic and roughness
   * factors (as they are on a standard material, approximated by `pbrLook`
   * on a Phong one), and its normal map when the material is textured (the
   * only face material that carries UVs). A material with no physically
   * based properties keeps Phong's defaults. Safe to re-run: it rebuilds
   * the look from the material's remembered base colour.
   */
  private _applyPbrLook(
    m: FaceMaterial,
    midStr: string,
    info: ViewerMaterialJs,
    textured: boolean,
  ): void {
    const base = (m.userData.baseColor as THREE.Color | undefined) ?? new THREE.Color(1, 1, 1)
    if (m.userData.kind === 'standard') {
      const standard = m as THREE.MeshStandardMaterial
      standard.color.copy(base)
      standard.metalness = Math.min(1, Math.max(0, info.metallic()))
      standard.roughness = Math.min(1, Math.max(0, info.roughness()))
    } else {
      const phong = m as THREE.MeshPhongMaterial
      if (!info.has_pbr()) {
        phong.color.copy(base)
        phong.shininess = 30
        phong.specular.setRGB(0x11 / 255, 0x11 / 255, 0x11 / 255)
        return
      }
      // The tint the palette colour gives a textured face, or the colour the
      // per-vertex colours carry: either way the palette entry's own colour.
      const look = phongLook(
        [info.r() / 255, info.g() / 255, info.b() / 255].map((c) =>
          new THREE.Color().setRGB(c, c, c, THREE.SRGBColorSpace).r,
        ) as [number, number, number],
        info.metallic(),
        info.roughness(),
      )
      phong.color.copy(base).multiplyScalar(look.diffuseScale)
      phong.shininess = look.shininess
      phong.specular.setRGB(look.specular[0], look.specular[1], look.specular[2])
    }
    if (textured && info.has_normal_map() && m.normalMap === null) {
      const key = `${midStr}:normal`
      if (!this.textureCache.has(key)) {
        const bytes = this.wasmScene.material_normal_map_bytes(BigInt(midStr))
        if (bytes !== undefined) {
          const url = URL.createObjectURL(new Blob([new Uint8Array(bytes)], { type: 'image/png' }))
          const t = new THREE.TextureLoader().load(url, () => {
            URL.revokeObjectURL(url)
            this.env.onTextureLoaded()
          })
          t.wrapS = THREE.RepeatWrapping
          t.wrapT = THREE.RepeatWrapping
          this.textureCache.set(key, t)
        }
      }
      const t = this.textureCache.get(key)
      if (t !== undefined) {
        m.normalMap = t
        m.needsUpdate = true
      }
    }
  }

  private _refreshObject(objectId: bigint): void {
    // Capture selectedness BEFORE the removal below: _removeObjectGroup
    // prunes the id from selectedObjectIds (correct for a real deletion),
    // which used to defeat the re-apply at the bottom of this method — a
    // transform/push-pull/undo rebuild of a selected object silently lost
    // its outline while the app-level selection (Outliner) kept it.
    const wasSelected = this.selectedObjectIds.includes(objectId)

    // Always remove the old group and rebuild: the kernel tessellates the
    // object afresh for this call (it keeps no render buffers of its own),
    // which is what a changed object needs anyway.
    if (this.objectGroups.has(objectId)) {
      this._removeObjectGroup(objectId)
    }

    const mesh = this._tryObjectMesh(objectId)
    if (mesh === null) {
      this.watertightMap.delete(objectId)
      return
    }
    try {
      const watertight = mesh.watertight()
      this.watertightMap.set(objectId, watertight)

      const positions = mesh.positions()
      const normals = mesh.normals()
      const indices = mesh.indices()
      const colors = srgbColorsToLinear(mesh.colors())
      const uvs = mesh.uvs()
      const groupMaterialIds = BigUint64Array.from(mesh.group_material_ids())
      const groupStarts = mesh.group_starts()
      const groupCounts = mesh.group_counts()
      const groupBacks = mesh.group_backs()
      const edgePositions = mesh.edge_positions()
      const tangentEdgePositions = mesh.tangent_edge_positions()

      // Face mesh — multi-material: one BufferGeometry with addGroup per material.
      const faceGeo = new THREE.BufferGeometry()
      faceGeo.setAttribute('position', new THREE.BufferAttribute(positions, 3))
      faceGeo.setAttribute('normal', new THREE.BufferAttribute(normals, 3))
      faceGeo.setAttribute('color', new THREE.BufferAttribute(colors, 3))
      faceGeo.setAttribute('uv', new THREE.BufferAttribute(uvs, 2))
      faceGeo.setIndex(new THREE.BufferAttribute(indices, 1))

      // Open (non-watertight) shells have inward-wound faces on some
      // triangles, so a single-sided material renders them invisible from
      // the "wrong" side (looks like an empty wireframe) — render those
      // double-sided. Standalone objects are never reflected (only instance
      // poses can be), so watertight ones keep the plain default FrontSide.
      const side = watertight ? THREE.FrontSide : THREE.DoubleSide
      const faceMaterials = this._buildMaterialArray(
        groupMaterialIds,
        groupStarts,
        groupCounts,
        faceGeo,
        side,
        false,
        groupBacks,
      )
      const facesMesh = new THREE.Mesh(faceGeo, faceMaterials)

      // Edge lines
      const edgeGeo = new THREE.BufferGeometry()
      edgeGeo.setAttribute('position', new THREE.BufferAttribute(edgePositions, 3))
      const edgeMat = new THREE.LineBasicMaterial({ color: this._edgeColor() })
      const edgesLines = new THREE.LineSegments(edgeGeo, edgeMat)

      const group = new THREE.Group()
      group.name = `Object_${objectId}`
      group.add(facesMesh)
      group.add(edgesLines)
      let tangentLines: THREE.LineSegments | null = null
      if (tangentEdgePositions.length > 0) {
        const tGeo = new THREE.BufferGeometry()
        tGeo.setAttribute('position', new THREE.BufferAttribute(tangentEdgePositions, 3))
        tangentLines = new THREE.LineSegments(tGeo, this._makeTangentEdgeMaterial())
        tangentLines.visible = this.tangentEdgesVisible
        group.add(tangentLines)
      }
      const imprints = this._buildImprintOverlay(objectId)
      if (imprints !== null) group.add(imprints)
      // Smooth: the cage the surface was made from, as thin wire.
      let cageLines: THREE.LineSegments | null = null
      const cagePositions = mesh.cage_edge_positions()
      if (cagePositions.length > 0) {
        const cGeo = new THREE.BufferGeometry()
        cGeo.setAttribute('position', new THREE.BufferAttribute(cagePositions, 3))
        cageLines = new THREE.LineSegments(cGeo, this._makeCageMaterial())
        cageLines.name = `ObjectCage_${objectId}`
        cageLines.visible = this.cageOverlayVisible
        group.add(cageLines)
      }

      this.objectsGroup.add(group)
      this.objectGroups.set(objectId, { objectId, facesMesh, edgesLines, tangentLines, cageLines, group, imprints })
      this.worldBatches.added(objectId)

      // Re-apply the selection highlight to the rebuilt nodes, and put the
      // id back into the renderer's selected list (the removal above pruned
      // it) so a later setSelected([]) still restores the normal colors.
      if (wasSelected) {
        this.selectedObjectIds.push(objectId)
        this._applyObjectColors(objectId, true)
      }
    } finally {
      mesh.free()
    }
  }

  private _removeObjectGroup(objectId: bigint): void {
    const g = this.objectGroups.get(objectId)
    if (g === undefined) return

    this.worldBatches.forget(objectId)
    this.faceMasks.delete(objectId)
    g.facesMesh.geometry.dispose()
    const mat = g.facesMesh.material
    if (Array.isArray(mat)) {
      for (const m of mat) {
        m.dispose()
      }
    } else {
      ;(mat as THREE.Material).dispose()
    }
    g.edgesLines.geometry.dispose()
    ;(g.edgesLines.material as THREE.Material).dispose()
    if (g.tangentLines !== null) {
      g.tangentLines.geometry.dispose()
      ;(g.tangentLines.material as THREE.Material).dispose()
    }
    if (g.cageLines != null) {
      g.cageLines.geometry.dispose()
      ;(g.cageLines.material as THREE.Material).dispose()
    }
    if (g.imprints !== null) this._disposeImprintOverlay(g.imprints)
    this.objectsGroup.remove(g.group)
    this.objectGroups.delete(objectId)
    // Drop any in-flight isolate-fade tween for this id (setHiddenFaded/
    // tickFades) — Shop Mode never mutates the document mid-fade, but this
    // keeps the map from ever referencing a disposed group regardless.
    this.fadeTweens.delete(`object:${objectId}`)
    this.watertightMap.delete(objectId)
    // If the removed object was selected, drop it from the selection
    this.selectedObjectIds = this.selectedObjectIds.filter((id) => id !== objectId)
  }

  /**
   * The drawing overlay for a world object (see `ObjectMeshGroup.imprints`):
   * one fat attached-orange line batch over every Topology-store edge of
   * the object on each of its drawing planes (owned sketch edges draw through
   * the sketch overlay) and one translucent attached-orange fill per
   * region over a face whose outer ring is wholly drawing edges (every hole
   * cut out, so a shape inside a shape reads as two fills, and a boss it was
   * drawn around is not tinted). Both use the sketch depth biases so they sit
   * in front of the coincident face and native edges without floating. Null
   * when the object carries no such drawing. Instanced (definition-member)
   * geometry gets no overlay in this version — its selection highlight still
   * poses correctly.
   */
  private _buildImprintOverlay(objectId: bigint): THREE.Group | null {
    if (!this.env.imprintOverlay) return null
    // (lines and fills are the attached/orange pair)
    // A foreign file's topology edges and faces draw as plain native edges;
    // the overlay returns the moment the user draws on the object (the
    // kernel clears the mark, and the rebuild re-reads it).
    const importedFn = (this.wasmScene as { object_is_imported?: (o: bigint) => boolean }).object_is_imported
    if (importedFn !== undefined && importedFn.call(this.wasmScene, objectId)) return null
    const planes = objectDrawingPlanes(this.wasmScene, objectId)
    if (planes.length === 0 || this.wasmScene.plane_units_json === undefined) return null
    const listing = this.wasmScene as PlaneUnitsScene
    const group = new THREE.Group()
    group.name = `Imprints_${objectId}`
    const lines: number[] = []
    for (const plane of planes) {
      const ctx = ctxOfObjectPlane(plane, objectId)
      // Through the per-revision cache the tools read too: the listing of a
      // dense mesh's plane is costly, and one refresh asks for it again.
      const pu = readPlaneUnits(listing, ctx)
      if (pu === null) continue
      for (const u of pu.units) {
        for (const e of u.edges) {
          if (e.store.kind !== 'topology') continue
          lines.push(e.a[0], e.a[1], e.a[2], e.b[0], e.b[1], e.b[2])
        }
      }
      for (const r of pu.regions) {
        if (r.over === null || r.extrude !== null || !ringAllDrawn(pu, r.outer)) continue
        const mesh = this._buildPlanarFillMesh(r.outer, r.holes, 'attached')
        if (mesh !== null) group.add(mesh)
      }
    }
    if (lines.length > 0) {
      group.add(
        this._drawLine(lines, 'attached'),
      )
    }
    return group.children.length > 0 ? group : null
  }

  private _disposeImprintOverlay(group: THREE.Group): void {
    for (const child of [...group.children]) {
      if (child instanceof LineSegments2) {
        this.fatLines.disposeSegments(child)
      } else if (child instanceof THREE.Mesh) {
        child.geometry.dispose()
        ;(child.material as THREE.Material).dispose()
      }
      group.remove(child)
    }
  }

  /** A translucent sketch-region fill over the planar polygon `outer` with
   *  `holes` cut out — `_buildRegionFillMesh`'s triangulation (Newell
   *  normal, project, ear-clip) lifted out so imprints share it. */
  private _buildPlanarFillMesh(outer: readonly V3[], holes: readonly V3[][], kind: DrawKind): THREE.Mesh | null {
    const n = outer.length
    if (n < 3) return null
    const verts3 = outer.map((p) => new THREE.Vector3(p[0], p[1], p[2]))
    const normal = new THREE.Vector3()
    for (let i = 0; i < n; i++) {
      const cur = verts3[i]
      const nxt = verts3[(i + 1) % n]
      normal.x += (cur.y - nxt.y) * (cur.z + nxt.z)
      normal.y += (cur.z - nxt.z) * (cur.x + nxt.x)
      normal.z += (cur.x - nxt.x) * (cur.y + nxt.y)
    }
    if (normal.lengthSq() < 1e-12) return null
    normal.normalize()
    const u = new THREE.Vector3()
    if (Math.abs(normal.z) < 0.9) u.set(0, 0, 1).cross(normal).normalize()
    else u.set(1, 0, 0).cross(normal).normalize()
    const v = new THREE.Vector3().crossVectors(normal, u).normalize()
    const to2 = (p: THREE.Vector3) => new THREE.Vector2(p.dot(u), p.dot(v))
    const pts2 = verts3.map(to2)
    const holes3 = holes.filter((h) => h.length >= 3).map((h) => h.map((p) => new THREE.Vector3(p[0], p[1], p[2])))
    const holes2 = holes3.map((h) => h.map(to2))
    let tris: number[][]
    try {
      tris = THREE.ShapeUtils.triangulateShape(pts2, holes2)
    } catch {
      return null
    }
    const all3 = verts3.concat(...holes3)
    const positions: number[] = []
    for (const tri of tris) {
      for (const idx of tri) {
        const p = all3[idx]
        if (p === undefined) return null
        positions.push(p.x, p.y, p.z)
      }
    }
    if (positions.length === 0) return null
    const geo = new THREE.BufferGeometry()
    geo.setAttribute('position', new THREE.BufferAttribute(new Float32Array(positions), 3))
    const mat = new THREE.MeshBasicMaterial({
      color: this._drawColor(kind, true),
      transparent: true,
      opacity: SKETCH_REGION_OPACITY,
      side: THREE.DoubleSide,
      depthWrite: false,
      polygonOffset: true,
      polygonOffsetFactor: DEPTH_BIAS.REGION_FILL,
      polygonOffsetUnits: DEPTH_BIAS.REGION_FILL,
      colorWrite: this._filmsDrawn(),
    })
    mat.userData.drawKind = kind
    return new THREE.Mesh(geo, mat)
  }

  /** Reflect the selected drawn shapes (plane-unit refs — lines, curves,
   *  shapes on a face or over the void) into a bright overlay over their line
   *  work. `segments` are flat WORLD segment endpoints (`geometryOf`), so
   *  instanced drawing needs no pose here. */
  setSelectedDraft(segments: Float32Array): void {
    this.selectedDraftSegments = segments
    this._rebuildImprintHighlight()
  }

  /**
   * Model Health's rim overlay (docs/design/import-health.md §5.3): every
   * rim of `overlay.ids` in `--status-leaky`, `overlay.warnIds` (non-manifold)
   * in `--status-warning`, and the current finding's rim brighter and
   * thicker. Depth-tested with a small bias so a rim reads on its own faces
   * without showing through the model. `null` clears it; the rim geometry is
   * read from the live document, so the caller re-sets on every change.
   */
  setHealthOverlay(overlay: HealthOverlay | null): void {
    const prev = this.healthOverlay
    this.healthOverlay = overlay
    const sameIds = (a: readonly bigint[], b: readonly bigint[]): boolean =>
      a === b || (a.length === b.length && a.every((v, i) => v === b[i]))
    const sameRims =
      prev !== null &&
      overlay !== null &&
      prev.rev === overlay.rev &&
      sameIds(prev.ids, overlay.ids) &&
      sameIds(prev.warnIds, overlay.warnIds) &&
      prev.segments === overlay.segments
    // Listed rims: the expensive read (every listed object's rims), kept while
    // only the current finding / preview moves.
    if (!sameRims) this._rebuildHealthRims()
    this._rebuildHealthFocus()
  }

  private _addHealthLine(
    into: LineSegments2[],
    positions: ArrayLike<number>,
    color: number,
    widthPx: number,
    renderOrder: number,
  ): void {
    if (positions.length === 0) return
    const line = this.fatLines.makeSegments(positions, {
      color,
      widthPx,
      depthTest: true,
      depthBias: DEPTH_BIAS.PREVIEW,
      renderOrder,
    })
    this.sketchGroup.add(line)
    into.push(line)
  }

  private _clearHealthLines(lines: LineSegments2[]): void {
    for (const line of lines) {
      this.fatLines.disposeSegments(line)
      this.sketchGroup.remove(line)
    }
    lines.length = 0
  }

  private _rebuildHealthRims(): void {
    this._clearHealthLines(this.healthRimLines)
    const overlay = this.healthOverlay
    if (overlay === null) return
    const dark = this.env.theme() === 'dark'
    // While isolated, only the isolated objects' rims draw.
    const keep = (ids: readonly bigint[]): bigint[] =>
      this.isolationFade === null ? [...ids] : ids.filter((id) => !this.hiddenObjectIds.has(id))
    const ids = keep(overlay.ids)
    const warnIds = keep(overlay.warnIds)
    // Loose segments (drawn faces Make Solid could not close): the same two
    // colors as the rims, not tied to any Object.
    // The sketches being made solid are selected, and their highlight (3.8 px,
    // render order 999, no depth test) would bury a 2.5 px line beneath it, so
    // these draw wider and after it: a colored band either side of the highlight.
    if (overlay.segments !== undefined) {
      // Open edges last: a non-planar loop's edges are also open, so the red
      // sits on the warn halo.
      this._addHealthLine(this.healthRimLines, overlay.segments.warn, dark ? 0xe8c84a : 0xb8860b, LOOSE_HEALTH_WIDTH_PX + 4, LOOSE_HEALTH_ORDER)
      this._addHealthLine(this.healthRimLines, overlay.segments.open, dark ? 0xe0714f : 0xc4543f, LOOSE_HEALTH_WIDTH_PX, LOOSE_HEALTH_ORDER + 1)
    }
    if (ids.length > 0) {
      this._addHealthLine(this.healthRimLines, this.wasmScene.health_rim_segments?.(BigUint64Array.from(ids)) ?? [], dark ? 0xe0714f : 0xc4543f, 2.5, 990)
    }
    if (warnIds.length > 0) {
      this._addHealthLine(this.healthRimLines, this.wasmScene.health_rim_segments?.(BigUint64Array.from(warnIds)) ?? [], dark ? 0xe8c84a : 0xb8860b, 2.5, 990)
    }
  }

  private _clearHealthPoints(): void {
    for (const cloud of this.healthPointClouds) {
      cloud.geometry.dispose()
      ;(cloud.material as THREE.Material).dispose()
      this.sketchGroup.remove(cloud)
    }
    this.healthPointClouds.length = 0
  }

  /** Dots at `positions` (`[x, y, z, …]`), a fixed size on screen. */
  private _addHealthPoints(positions: ArrayLike<number>, color: number): void {
    if (positions.length < 3) return
    const geometry = new THREE.BufferGeometry()
    geometry.setAttribute('position', new THREE.BufferAttribute(Float32Array.from(positions), 3))
    const material = new THREE.PointsMaterial({ color, size: 7, sizeAttenuation: false, depthTest: false, transparent: true })
    const cloud = new THREE.Points(geometry, material)
    cloud.renderOrder = 993
    cloud.frustumCulled = false
    this.sketchGroup.add(cloud)
    this.healthPointClouds.push(cloud)
  }

  private _rebuildHealthFocus(): void {
    this._clearHealthLines(this.healthFocusLines)
    this._clearHealthPoints()
    const overlay = this.healthOverlay
    if (overlay === null) return
    const dark = this.env.theme() === 'dark'
    if (overlay.current !== null) {
      this._addHealthLine(
        this.healthFocusLines,
        this.wasmScene.health_rim_highlight?.(overlay.current.id, overlay.current.rim) ?? [],
        dark ? 0xffb199 : 0xff3b14,
        5,
        991,
      )
    }
    // Mend preview: points that would merge in the rim red, points that
    // would split in blue (the warning gold vanishes on the orange selection
    // fill).
    if (overlay.mendPoints != null) {
      this._addHealthPoints(overlay.mendPoints.merge, dark ? 0xe0714f : 0xc4543f)
      this._addHealthPoints(overlay.mendPoints.split, dark ? 0x79b8ff : 0x1f6feb)
    }
    // Close-button preview: the rims that will gain a face, in the solid color.
    for (const { id, rim } of overlay.capPreview ?? []) {
      this._addHealthLine(this.healthFocusLines, this.wasmScene.health_rim_highlight?.(id, rim) ?? [], dark ? 0x5fce80 : 0x2f9e57, 4, 992)
    }
  }

  private _rebuildImprintHighlight(): void {
    if (this.imprintHighlight !== null) {
      this.fatLines.disposeSegments(this.imprintHighlight)
      this.sketchGroup.remove(this.imprintHighlight)
      this.imprintHighlight = null
    }
    if (this.selectedDraftSegments.length === 0) return
    this.imprintHighlight = this.fatLines.makeSegments(new Float32Array(this.selectedDraftSegments), {
      color: EDGE_COLOR_SELECTED,
      widthPx: SKETCH_HIGHLIGHT_WIDTH_PX,
      depthTest: false,
    })
    this.imprintHighlight.renderOrder = 999
    this.sketchGroup.add(this.imprintHighlight)
  }

  /**
   * Rebuild lines and region fills for EVERY sketch in the document (the
   * document holds many first-class sketches). Call after any sketch mutation,
   * extrusion, or scene undo/redo.
   *
   * All sketches' edges are merged into one LineSegments buffer; each region is
   * a triangle-fan fill keyed by `${sketchHandle}:${regionHandle}`.
   */
  refreshAllSketches(): void {
    // Every mutation (and every hide/unhide) lands here: what the plane-unit
    // listings answer may have changed, so drop their cache.
    invalidatePlaneUnits()
    bumpPickDocumentGeneration()
    this.drawColors = this._readDrawColors()
    this._clearSketchLines()
    this._clearSketchRegions()

    const allLinePositions: number[] = []
    const attachedLinePositions: number[] = []
    const plainLinePositions: number[] = []
    for (const sketchHandle of this.wasmScene.sketch_ids()) {
      // Read per rebuild, never cached: a kernel edit clears the mark.
      const kind = this._sketchDrawKind(sketchHandle)
      if (!this._drawsSketchKind(kind)) continue
      const out = kind === 'plain' ? plainLinePositions : kind === 'attached' ? attachedLinePositions : allLinePositions
      const linePositions = this.wasmScene.sketch_lines(sketchHandle)
      for (let i = 0; i < linePositions.length; i++) {
        out.push(linePositions[i])
      }
      // Imported drawing is plain edge ink: no region fill.
      if (kind !== 'plain') this._buildRegionFills(sketchHandle, kind)
    }

    if (allLinePositions.length > 0) {
      // Fat lines (LineSegments2) — a plain THREE.LineSegments ignores
      // `linewidth` on WebGL and renders 1px, which read as almost-invisible
      // sketch edges (Refinement pass). `transparent: true` so the
      // sketch-isolation fade can animate opacity. Resolution is kept current
      // by the fat-line registry (makeFatSegments registers the material;
      // Viewport calls updateFatLineResolutions on mount/resize).
      // Sketch lines are coincident with the object edges they were
      // consumed into (and with each other across sketches); `_drawLine`
      // biases them one rung in front of native edges so the tie is
      // deterministic (depthPolicy.ts).
      this.sketchLines = this._drawLine(allLinePositions, 'free')
      this.sketchGroup.add(this.sketchLines)
    }
    if (attachedLinePositions.length > 0) {
      this.sketchLinesAttached = this._drawLine(attachedLinePositions, 'attached')
      this.sketchGroup.add(this.sketchLinesAttached)
    }
    if (plainLinePositions.length > 0) {
      this.sketchLinesPlain = this._drawLine(plainLinePositions, 'plain')
      this.sketchGroup.add(this.sketchLinesPlain)
    }

    // Sketches DRAWN INSIDE A COMPONENT (component-edit-parity.md Finding 1)
    // are a separate document-level list (`component_member_sketches`, per
    // instance) from the world sketches walked above — rebuild those too so
    // every sketch mutation/undo/redo keeps both in sync.
    this._refreshDefSketches()

    // Fresh drafting materials start unclipped; the active cut applies to
    // them as to any solid (see the section-plane notes below).
    this._reassertSectionClip()
    // Rebuilt sketch geometry starts at full strength; re-apply the fade.
    this._applySketchIsolation()
    // Rebuilt def-sketch groups also start VISIBLE regardless of their
    // instance's hidden state — reassert it here too (delta-review finding:
    // this was the third rebuild path, alongside `refreshTouched`/
    // `refreshInstances`, that skipped it and let a hidden instance's
    // def-sketch group come back into view on any sketch mutation/undo/redo).
    this._applyHidden()
    // Re-assert the selection overlay after a rebuild (a deleted selected
    // sketch's highlight drops out; a surviving one's geometry may have moved).
    this._rebuildSketchHighlight()
  }

  /**
   * Rebuild every LIVE instance's rendered definition-owned sketches
   * (component-edit-parity.md Finding 1): the kernel mints these in
   * definition-local coordinates and they render/pick through EVERY instance
   * of their definition, transformed by that instance's pose — exactly like
   * a definition member OBJECT (`_rebuildMemberBatches`/`_materialize`).
   * `component_member_sketches` is already filtered to LIVE sketches only
   * (an undone/deleted one is not returned — hide-not-delete respected at
   * the wasm boundary, mirroring `component_member_objects`), so nothing
   * further needs filtering here.
   *
   * A definition's drawing is asked for once, and its geometry built once per
   * sketch; each instance adds a row per sketch placement, its pose composed
   * with the placement's in double precision.
   *
   * Called from `refreshAllSketches` (sketch mutation/undo/redo/extrusion),
   * `refreshInstances` (instance/definition membership or pose changes), and
   * `refreshTouched` (the incremental per-commit path) — sketch geometry is
   * lightweight enough that a full rebuild on every one of those call sites
   * is simpler and safer than diffing, matching `refreshAllSketches`'s own
   * "clear and rebuild from scratch" posture.
   */
  private _refreshDefSketches(): void {
    this._clearDefDrawing()
    if (!this._mayDrawDefinitionSketches()) {
      this._reassertSectionClip()
      return
    }
    const sources = new Map<bigint, DefSketchSource | null>()
    const layouts = new Map<bigint, DefDrawLayout>()
    const placed: { id: bigint; pose: Float64Array; layout: DefDrawLayout }[] = []
    for (const instanceId of this.wasmScene.instance_ids()) {
      const pose = this.wasmScene.instance_pose(instanceId)
      const def = this.wasmScene.instance_def(instanceId)
      if (pose === undefined || def === undefined) continue
      let layout = layouts.get(def)
      if (layout === undefined) {
        layout = this._defDrawLayout(instanceId, sources)
        layouts.set(def, layout)
      }
      if (layout.entries.length > 0) placed.push({ id: instanceId, pose, layout })
    }
    if (placed.length > 0) this._buildDefDrawing(placed, sources)
    // The batches were built with fresh, unclipped materials; the callers'
    // own section-clip reassertion may have run before this rebuild
    // (`refreshTouched` syncs materialized instances first), so reassert the
    // active cut onto them here, whichever caller got us here.
    this._reassertSectionClip()
  }

  /**
   * One definition's drawing, asked of one of its instances (every instance of
   * a definition draws the same list). `instance_sketch_placements`: the
   * kernel's one walk of what the instance draws — its definition's own
   * sketches and every nested definition's, each with the pose into the
   * instance's frame; a definition on loan to an open session shows the
   * session's live drawing at the inverse session pose, so a sibling placement
   * shows lines drawn inside the session as they are drawn (ARCHITECTURE.md
   * 2.11). An instance's own visibility is applied at draw time, not here.
   */
  private _defDrawLayout(instanceId: bigint, sources: Map<bigint, DefSketchSource | null>): DefDrawLayout {
    const layout: DefDrawLayout = { entries: [], boxes: new Map() }
    const placements = this.wasmScene.instance_sketch_placements(instanceId)
    try {
      if (placements.is_empty()) return layout
      const sketches = placements.sketches()
      const poses = placements.poses()
      for (let k = 0; k < sketches.length; k++) {
        const sketch = sketches[k]
        let source = sources.get(sketch)
        if (source === undefined) {
          source = this._defSketchSource(sketch)
          sources.set(sketch, source)
        }
        if (source === null) continue
        const pose = Array.from({ length: 12 }, (_, j) => poses[k * 12 + j])
        layout.entries.push({ sketch, pose })
        let box = layout.boxes.get(source.kind)
        if (box === undefined) {
          box = new THREE.Box3()
          layout.boxes.set(source.kind, box)
        }
        for (let i = 0; i + 2 < source.segments.length; i += 3) {
          const p = applyAffineToPoint(pose, [source.segments[i], source.segments[i + 1], source.segments[i + 2]])
          box.expandByPoint(_boundsPoint.set(p[0], p[1], p[2]))
        }
      }
    } finally {
      placements.free()
    }
    return layout
  }

  /** One definition-owned sketch's lines and region fills in its own
   *  coordinates, or `null` when it draws nothing. */
  private _defSketchSource(sketch: bigint): DefSketchSource | null {
    // Read per rebuild, never cached: a kernel edit clears the mark.
    const kind = this._sketchDrawKind(sketch)
    if (!this._drawsSketchKind(kind)) return null
    const lines = this.wasmScene.sketch_lines(sketch)
    const segments = Float32Array.from(lines.subarray(0, lines.length - (lines.length % 6)))
    const fills: DefSketchSource['fills'] = []
    // Imported drawing is plain edge ink: no region fill.
    if (kind !== 'plain') {
      for (const region of this.wasmScene.sketch_regions(sketch)) {
        const boundary = this.wasmScene.region_boundary(sketch, region)
        const positions = boundary.length < 9 ? null : triangulatePlanarLoop(boundary)
        if (positions !== null) fills.push({ region, positions: new Float32Array(positions) })
      }
    }
    if (segments.length === 0 && fills.length === 0) return null
    return { kind, segments, fills, matrices: [], slots: [] }
  }

  private _buildDefDrawing(
    placed: { id: bigint; pose: Float64Array; layout: DefDrawLayout }[],
    sources: Map<bigint, DefSketchSource | null>,
  ): void {
    // Rows first: one instance at a time, so its rows in any one batch are
    // contiguous.
    const instanceRanges: { sketch: bigint; start: number; count: number }[][] = []
    for (let slot = 0; slot < placed.length; slot++) {
      const { pose, layout } = placed[slot]
      const ranges = new Map<bigint, { sketch: bigint; start: number; count: number }>()
      for (const entry of layout.entries) {
        const source = sources.get(entry.sketch)!
        let range = ranges.get(entry.sketch)
        if (range === undefined) {
          range = { sketch: entry.sketch, start: source.slots.length, count: 0 }
          ranges.set(entry.sketch, range)
        }
        range.count++
        composeAffine(pose, entry.pose, source.matrices)
        source.slots.push(slot)
      }
      instanceRanges.push([...ranges.values()])
    }

    const states = new DefInstanceStates(placed.length, this.env.maxTextureSize)
    this.defDrawStates = states
    const ordered = [...sources]
      .filter((e): e is [bigint, DefSketchSource] => e[1] !== null && e[1].slots.length > 0)
      .sort((a, b) => DEF_DRAW_KIND_ORDER[a[1].kind] - DEF_DRAW_KIND_ORDER[b[1].kind])
    for (const [sketch, source] of ordered) {
      const batch = new DefDrawBatch({
        segments: source.segments,
        fills: source.fills,
        matrices: source.matrices,
        slots: source.slots,
        states,
        makeLineMaterial: () => this._makeDefLineMaterial(source.kind),
        makeFillMaterial: () => this._makeRegionFillMaterial(source.kind),
        maxTextureSize: this.env.maxTextureSize,
      })
      for (const o of batch.objects()) {
        // oxlint-disable-next-line lingui/no-unlocalized-strings -- object names
        o.name = `DefBatch_${sketch}`
        this.sketchGroup.add(o)
      }
      this.defDrawBatches.set(sketch, batch)
    }

    const pose = new THREE.Matrix4()
    const box = new THREE.Box3()
    placed.forEach((p, slot) => {
      const rows: DefDrawRows = {
        slot,
        ranges: instanceRanges[slot].map((r) => ({ batch: this.defDrawBatches.get(r.sketch)!, start: r.start, count: r.count })),
        box: new THREE.Box3(),
        // What a new batch is written as.
        visible: true,
        dimmed: false,
      }
      pose.copy(rowMajorToMatrix4(p.pose))
      for (const local of p.layout.boxes.values()) {
        if (!local.isEmpty()) rows.box.union(box.copy(local).applyMatrix4(pose))
      }
      this.defDrawRows.set(p.id, rows)
    })
    this.defDrawBounds = makeDrawingBounds((target) => this._defDrawingWorldBox(target))
    this.sketchGroup.add(this.defDrawBounds)
    this._writeDefDrawingState()
  }

  /** World bounds of the definition drawing of every instance not hidden. */
  private _defDrawingWorldBox(target: THREE.Box3): THREE.Box3 {
    for (const [id, rows] of this.defDrawRows) {
      if (!this.hiddenInstanceIds.has(id)) target.union(rows.box)
    }
    return target
  }

  /** Carry the hidden set and the editing context into the definition
   * drawing: each instance's visible flag and dim factor, and which of the
   * lit or dimmed fill meshes its rows are in. */
  private _writeDefDrawingState(): void {
    const states = this.defDrawStates
    if (states === null) return
    const anyContextActive = this.activeLitSet !== null || this.activeLitInstanceSet !== null
    const dim = this._dimOpacity()
    const dimmedBatches = new Set<DefDrawBatch>()
    for (const [id, rows] of this.defDrawRows) {
      const visible = !this.hiddenInstanceIds.has(id)
      const dimmed = anyContextActive && !(this.activeLitInstanceSet?.has(id) ?? false)
      states.set(rows.slot, visible, dimmed ? dim : 1)
      if (dimmed) for (const r of rows.ranges) dimmedBatches.add(r.batch)
      if (visible === rows.visible && dimmed === rows.dimmed) continue
      rows.visible = visible
      rows.dimmed = dimmed
      for (const r of rows.ranges) r.batch.setFillRows(r.start, r.count, visible, dimmed)
    }
    for (const batch of this.defDrawBatches.values()) {
      for (const part of batch.lines) part.mesh.material.transparent = dimmedBatches.has(batch)
      for (const fill of batch.fills) {
        fill.lit.material.opacity = SKETCH_REGION_OPACITY
        fill.dim.material.opacity = dim * 0.5
      }
    }
    if (this.defDrawBounds !== null) this.defDrawBounds.boundingBox = null
  }

  private _defLineMaterials(): LineMaterial[] {
    return [...this.defDrawBatches.values()].flatMap((b) => b.lines.map((l) => l.mesh.material))
  }

  private _defFillMeshes(): THREE.InstancedMesh<THREE.BufferGeometry, THREE.MeshBasicMaterial>[] {
    return [...this.defDrawBatches.values()].flatMap((b) => b.fills.flatMap((f) => [f.lit, f.dim]))
  }

  /**
   * Cheap conservative test of whether any instance could draw lines from
   * inside a definition (mirrors the kernel's `has_definition_drawing`, which
   * the wasm surface does not expose): some definition renders a sketch
   * (`component_rendered_sketches` is the session's live drawing while a
   * definition is on loan, so an open component session counts too).
   * Nested definitions are components themselves, so checking each one
   * covers every placement. `false` lets a refresh skip the per-instance
   * placement walk entirely.
   */
  private _mayDrawDefinitionSketches(): boolean {
    for (const c of this.wasmScene.component_ids()) {
      if (this.wasmScene.component_rendered_sketches(c).length > 0) return true
    }
    return false
  }

  /** Dispose and clear the definition drawing. */
  private _clearDefDrawing(): void {
    for (const batch of this.defDrawBatches.values()) {
      for (const o of batch.objects()) this.sketchGroup.remove(o)
      batch.dispose((m) => this.fatLines.disposeMaterial(m))
    }
    this.defDrawBatches.clear()
    this.defDrawRows.clear()
    this.defDrawStates?.dispose()
    this.defDrawStates = null
    if (this.defDrawBounds !== null) {
      this.sketchGroup.remove(this.defDrawBounds)
      this.defDrawBounds.geometry.dispose()
      ;(this.defDrawBounds.material as THREE.Material).dispose()
      this.defDrawBounds = null
    }
  }

  /**
   * Build translucent fill meshes for one sketch's closed regions. For M1
   * rectangles each boundary is a convex polygon, so a triangle fan from
   * vertex 0 is correct. Every closed region fills and picks — all of them
   * extrude (interpenetration is allowed everywhere in Hew).
   */
  private _buildRegionFills(sketchHandle: bigint, kind: DrawKind): void {
    const regionHandles = this.wasmScene.sketch_regions(sketchHandle)
    for (let i = 0; i < regionHandles.length; i++) {
      const regionHandle = regionHandles[i]
      const mesh = this._buildRegionFillMesh(sketchHandle, regionHandle, kind)
      if (mesh === null) continue
      this.sketchGroup.add(mesh)
      this.sketchRegionMeshes.set(`${sketchHandle}:${regionHandle}`, mesh)
    }
  }

  /**
   * Build one sketch region's translucent fill mesh (not yet added to any
   * group), or `null` for a degenerate region (fewer than 3 boundary vertices, or a near-zero
   * polygon normal).
   */
  private _buildRegionFillMesh(sketchHandle: bigint, regionHandle: bigint, kind: DrawKind): THREE.Mesh | null {
    const boundary = this.wasmScene.region_boundary(sketchHandle, regionHandle)
    // boundary is flat [x0,y0,z0, x1,y1,z1, ...]; n vertices
    const n = Math.floor(boundary.length / 3)
    if (n < 3) return null

    // Robust planar triangulation (`triangulatePlanarLoop`): the old code
    // fanned from vertex 0, which is only correct for CONVEX polygons — a
    // non-convex region (an L-shaped or freehand polyline sketch) produced
    // overlapping/absent triangles, so its fill "only sometimes" appeared
    // (Refinement pass). Triangles land at the original 3D verts — exactly
    // in the region's plane. (A former +1mm lift along the normal, there to
    // dodge z-fighting, made ground fills visibly float at cm scale; the
    // REGION_FILL depth bias below replaces it.)
    const positions = triangulatePlanarLoop(boundary)
    if (positions === null) return null

    const geo = new THREE.BufferGeometry()
    geo.setAttribute('position', new THREE.BufferAttribute(new Float32Array(positions), 3))
    return new THREE.Mesh(geo, this._makeRegionFillMaterial(kind))
  }

  /** The translucent film of a sketch region. */
  private _makeRegionFillMaterial(kind: DrawKind): THREE.MeshBasicMaterial {
    const mat = new THREE.MeshBasicMaterial({
      color: this._drawColor(kind, true),
      transparent: true,
      opacity: SKETCH_REGION_OPACITY,
      side: THREE.DoubleSide,
      depthWrite: false,
      // No depth write (a translucent film never occludes), but it still
      // depth-TESTS — bias it in front of the coincident native edge lines
      // and its host face so the test never ties (depthPolicy.ts).
      polygonOffset: true,
      polygonOffsetFactor: DEPTH_BIAS.REGION_FILL,
      polygonOffsetUnits: DEPTH_BIAS.REGION_FILL,
      colorWrite: this._filmsDrawn(),
    })
    mat.userData.drawKind = kind
    return mat
  }

  /**
   * Rebuild all construction-guide geometry from the WASM scene.
   * Call after any guide mutation (add/delete/delete-all) — mirrors
   * `refreshAllSketches`'s "clear and rebuild from scratch" approach since
   * guide counts are small and this is cheap.
   *
   * Line guides render as a stippled segment (the guide's own dash
   * pattern; short dashes by default) through `origin` along
   * `direction`, sized to the view each frame (`updateGuideExtents` — a
   * fixed long segment breaks depth ordering on the face a guide lies on);
   * point guides render as a small
   * dashed-free cross marker centered at `position`. Both use the muted
   * construction color GUIDE_COLOR, distinct from edges/axes/sketch lines.
   */
  refreshGuides(): void {
    this._clearGuides()

    const linePositions: number[] = []
    const lineDistances: number[] = []
    const lineStipples: number[] = []
    const markerPositions: number[] = []

    for (const guideId of this.wasmScene.guide_ids?.() ?? []) {
      const kind = this.wasmScene.guide_kind?.(guideId)
      const geometry = this.wasmScene.guide_geometry?.(guideId)
      if (kind === undefined || geometry === undefined) continue

      if (kind === 'line') {
        // [ox, oy, oz, dx, dy, dz, from, to]; the span is absent (infinite)
        // in the 6-element form.
        const [ox, oy, oz, dx, dy, dz] = geometry
        const { lo, hi } = guideSpanOf(geometry)
        const len = Math.sqrt(dx * dx + dy * dy + dz * dz)
        if (len < 1e-9) continue
        const ux = dx / len
        const uy = dy / len
        const uz = dz / len

        // One solid segment per guide; the dashed look comes from a
        // LineDashedMaterial whose dash/gap sizes are kept screen-constant
        // (updateGuideDashScale) so dashes don't balloon to metres when zoomed
        // out. The segment's endpoints and per-vertex `lineDistance` (the
        // dash phase: the signed distance along the guide from its origin)
        // are written by `_writeGuideWindow`.
        // The initial stretch stays on the guide's span; a span that misses
        // it collapses to a point until the first extents update.
        const h = GUIDE_INITIAL_HALF_LENGTH
        const near = Math.min(Math.max(0, lo), hi)
        const [s0, s1] = stretchToUse(-h, h, lo, hi) ?? [near, near]
        linePositions.push(
          ox + ux * s0, oy + uy * s0, oz + uz * s0,
          ox + ux * s1, oy + uy * s1, oz + uz * s1,
        )
        lineDistances.push(s0, s1)
        const stipple = this.wasmScene.guide_dash?.(guideId) ?? GUIDE_DEFAULT_STIPPLE
        lineStipples.push(stipple, stipple)
        this.guideDefs.push({ o: [ox, oy, oz], d: [ux, uy, uz], lo, hi, stipple, win: null })
      } else if (kind === 'point') {
        // [x, y, z] — a small 3-axis cross marker.
        const [x, y, z] = geometry
        const k = GUIDE_POINT_MARKER_HALF_SIZE
        markerPositions.push(
          x - k, y, z,  x + k, y, z,
          x, y - k, z,  x, y + k, z,
          x, y, z - k,  x, y, z + k,
        )
      }
    }

    if (linePositions.length > 0) {
      const geo = new THREE.BufferGeometry()
      geo.setAttribute('position', new THREE.BufferAttribute(new Float32Array(linePositions), 3))
      // dashSize/gapSize are placeholders — updateGuideDashScale() sets the
      // screen-constant values every frame from the camera distance.
      const mat = new THREE.LineDashedMaterial({ color: GUIDE_COLOR, dashSize: 0.05, gapSize: 0.05 })
      applyGuideStipple(mat)
      geo.setAttribute('lineDistance', new THREE.BufferAttribute(new Float32Array(lineDistances), 1))
      // Each guide's own dash pattern (its 16-bit stipple mask), per vertex.
      geo.setAttribute('stipple', new THREE.BufferAttribute(new Float32Array(lineStipples), 1))
      this.guideLines = new THREE.LineSegments(geo, mat)
      // The segment is rewritten as the view moves; its bounding sphere would
      // go stale, and a guide is always at least partly in view when drawn.
      this.guideLines.frustumCulled = false
      this.guidesGroup.add(this.guideLines)
    }

    if (markerPositions.length > 0) {
      const geo = new THREE.BufferGeometry()
      geo.setAttribute('position', new THREE.BufferAttribute(new Float32Array(markerPositions), 3))
      const mat = new THREE.LineBasicMaterial({ color: GUIDE_COLOR })
      this.guideMarkers = new THREE.LineSegments(geo, mat)
      this.guidesGroup.add(this.guideMarkers)
    }

    // Re-assert the selection overlay after a rebuild (the selected guide's
    // geometry may have changed; a deleted one drops out).
    this._rebuildGuideHighlight()
  }

  /** Dispose and clear the current guide line/marker geometry, if any. */
  private _clearGuides(): void {
    if (this.guideLines !== null) {
      this.guideLines.geometry.dispose()
      ;(this.guideLines.material as THREE.Material).dispose()
      this.guidesGroup.remove(this.guideLines)
      this.guideLines = null
      this.lastGuideDashSize = -1
      this.guideDefs = []
    }
    if (this.guideMarkers !== null) {
      this.guideMarkers.geometry.dispose()
      ;(this.guideMarkers.material as THREE.Material).dispose()
      this.guidesGroup.remove(this.guideMarkers)
      this.guideMarkers = null
    }
  }

  /** Mark `ids` as the selected guides and redraw their bright overlay;
   * an empty list clears it. The caller schedules the render. */
  setSelectedGuides(ids: readonly bigint[]): void {
    this.selectedGuideIds = ids
    this._rebuildGuideHighlight()
  }

  /** (Re)build the bright overlay for the selected guides — a solid
   * line/cross each in the selection color, drawn on top so they read as
   * picked over the dashed grey. A guide that no longer exists is skipped;
   * with none left the overlay is cleared. */
  private _rebuildGuideHighlight(): void {
    if (this.guideHighlight !== null) {
      this.guideHighlight.geometry.dispose()
      ;(this.guideHighlight.material as THREE.Material).dispose()
      this.guidesGroup.remove(this.guideHighlight)
      this.guideHighlight = null
    }
    const pts: number[] = []
    for (const id of this.selectedGuideIds) {
      const kind = this.wasmScene.guide_kind?.(id)
      const geometry = this.wasmScene.guide_geometry?.(id)
      if (kind === undefined || geometry === undefined) continue
      const overlay = guideOverlayPositions(kind, geometry)
      if (overlay !== null) for (const v of overlay) pts.push(v)
    }
    if (pts.length === 0) return
    const geo = new THREE.BufferGeometry()
    geo.setAttribute('position', new THREE.BufferAttribute(new Float32Array(pts), 3))
    const mat = new THREE.LineBasicMaterial({ color: EDGE_COLOR_SELECTED, depthTest: false })
    this.guideHighlight = new THREE.LineSegments(geo, mat)
    this.guideHighlight.renderOrder = 999
    this.guidesGroup.add(this.guideHighlight)
  }

  /** Show/hide all construction guides (View ▸ Guides toggle). */
  setGuidesVisible(visible: boolean): void {
    this.guidesGroup.visible = visible
  }

  // ------------------------------------------------------------ annotations
  //
  // Dimension / leader-text annotations (docs/design/dimensions-text.md,
  // depth/gap/radial-geometry fixes in docs/design/dimensions-playtest2.md).
  // Kernel owns the geometry (anchors, offset/leader vectors, a radial
  // dimension's captured circle); `refreshAnnotations()` pulls that into
  // `annotationBase` (camera-independent — extension lines, arrowheads, the
  // radial measured run + centre tick, everything a wasm read produces) and
  // one billboarded text quad per annotation. `updateAnnotationBillboards()`
  // then runs EVERY FRAME to lay out what DOES depend on the camera: the
  // dimension-line/label gap (§2) and the view-direction depth bias (§1) —
  // rebuilding the merged fat-line batches from `annotationBase` plus that
  // per-frame layout ("clear and rebuild from scratch" like `refreshGuides`,
  // now paid per camera-changed frame instead of per mutation — annotation
  // counts are small enough that this is still cheap, and it's what lets a
  // merged multi-annotation batch track a live orbit without per-vertex GPU
  // attribute plumbing).

  /**
   * Rebuild all annotation geometry from the WASM scene. Call after any
   * annotation mutation (create/update/delete), and alongside
   * `refreshGuides()` at every general document-mutation call site — a
   * transform/boolean/undo/redo can re-anchor or DETACH a live annotation
   * (kernel-side geometric re-anchoring, docs/design/dimensions-text.md),
   * and this is what picks that up on the render side.
   *
   * Builds an initial (camera-independent: unbroken dimension line) paint
   * immediately, exactly like `annotationBillboards`' pre-existing "position
   * set here, oriented/sized every frame" split — `updateAnnotationBillboards`
   * (called every render frame) corrects the label/line gap on the very next
   * frame, so this is at most a one-frame nicety gap, not a correctness one.
   * The depth bias itself (`DEPTH_BIAS.ANNOTATION`, a `polygonOffset` on the
   * material) is constant and applied from the first paint — unlike the old
   * per-vertex world-space nudge, it needs no per-frame camera input.
   */
  refreshAnnotations(): void {
    // An annotation on a hidden tag is not drawn (nor picked: picking reads
    // the same shown set).
    const liveIds = new Set(shownAnnotationIds(this.wasmScene))
    for (const id of [...this.annotationBillboards.keys()]) {
      if (!liveIds.has(id)) {
        const billboard = this.annotationBillboards.get(id)
        billboard?.dispose()
        if (billboard !== undefined) this.annotationsGroup.remove(billboard.mesh)
        this.annotationBillboards.delete(id)
        this.annotationBase.delete(id)
        this.annotationFlipState.delete(id)
      }
    }

    for (const id of liveIds) {
      const info = this._buildAnnotationBase(id)
      if (info === null) continue // torn read — keep whatever was there before
      this.annotationBase.set(id, info)

      let billboard = this.annotationBillboards.get(id)
      if (billboard === undefined) {
        billboard = new TextBillboard(ANNOTATION_TEXT_SCREEN_PX, ANNOTATION_TEXT_RENDER_ORDER, DEPTH_BIAS.ANNOTATION)
        this.annotationsGroup.add(billboard.mesh)
        this.annotationBillboards.set(id, billboard)
      }
      billboard.mesh.position.set(info.textAnchor[0], info.textAnchor[1], info.textAnchor[2])
    }

    this._rebuildAnnotationLineBatches()
    this._rebuildAnnotationHighlight()
  }

  /**
   * Resolve one live annotation's CAMERA-INDEPENDENT render data (see
   * `AnnotationRenderInfo`). `null` if `id` is stale/hidden or any
   * anchor/geometry query comes back `undefined` (a torn read mid-mutation —
   * refreshAnnotations is always called after a committed change, so this
   * should not happen in practice, but a torn read must never throw
   * mid-rebuild).
   */
  private _buildAnnotationBase(id: bigint): AnnotationRenderInfo | null {
    const kind = this.wasmScene.annotation_kind(id)
    if (kind === undefined) return null
    const detached = this.wasmScene.annotation_detached(id) ?? false

    if (kind === 'linear') {
      const a = this.wasmScene.annotation_anchor_point(id, 0)
      const b = this.wasmScene.annotation_anchor_point(id, 1)
      const offset = this.wasmScene.annotation_offset(id)
      const plane = this.wasmScene.annotation_plane(id)
      if (a === undefined || b === undefined || offset === undefined || plane === undefined) return null
      const a1: V3 = [a[0] + offset[0], a[1] + offset[1], a[2] + offset[2]]
      const b1: V3 = [b[0] + offset[0], b[1] + offset[1], b[2] + offset[2]]

      // Extension lines: anchor -> (anchor+offset), overshot slightly past
      // the dimension line (the small CAD-drafting convention). These never
      // move with the camera, so they're part of `fixed`, not `dimLine`.
      const fixed: number[] = []
      const arrows: AnnotationArrow[] = []
      fixed.push(a[0], a[1], a[2], a1[0], a1[1], a1[2])
      fixed.push(b[0], b[1], b[2], b1[0], b1[1], b1[2])
      const marks: AnnotationScreenMarks = { overshoots: [], ticks: [] }
      const offsetLen = Math.hypot(offset[0], offset[1], offset[2])
      if (offsetLen > 1e-9) {
        const od: V3 = [offset[0] / offsetLen, offset[1] / offsetLen, offset[2] / offsetLen]
        const maxLen = offsetLen * ANNOTATION_EXTENSION_OVERSHOOT_FRAC
        marks.overshoots.push({ from: a1, dir: od, maxLen }, { from: b1, dir: od, maxLen })
      }

      // Arrowheads: a small in-plane V at each end, tip at the endpoint,
      // wings spread perpendicular to the a1-b1 line within `plane`. These
      // are anchored to the TRUE a1/b1 endpoints regardless of where the
      // §2 gap ends up, so they're `fixed` too.
      const planeNormal: V3 = [plane[3], plane[4], plane[5]]
      const dx = b1[0] - a1[0], dy = b1[1] - a1[1], dz = b1[2] - a1[2]
      const len = Math.hypot(dx, dy, dz)
      // The dimension line's own direction — also the label's inline text
      // alignment (dimensions-text.md Finding 2); `null` for a degenerate
      // (zero-length) line, which falls back to billboarding rather than an
      // undefined basis.
      let alignDir: V3 | null = null
      if (len > 1e-9) {
        const dir: V3 = [dx / len, dy / len, dz / len]
        alignDir = dir
        const perp = normalizeV3(crossV3(planeNormal, dir))
        if (perp !== null) {
          const maxLen = arrowMaxLength(len, 2)
          arrows.push({ tip: a1, dir, perp, maxLen })
          arrows.push({ tip: b1, dir: [-dir[0], -dir[1], -dir[2]], perp, maxLen })
        }
      }

      const dist = Math.hypot(b[0] - a[0], b[1] - a[1], b[2] - a[2])
      const override = this.wasmScene.annotation_text_override(id)
      const label = override ?? this.env.formatLength(dist)
      const textAnchor: V3 = [(a1[0] + b1[0]) / 2, (a1[1] + b1[1]) / 2, (a1[2] + b1[2]) / 2]
      const orient = alignDir !== null ? { alignDir, planeNormal } : null
      return { detached, label, orient, fixed, arrows, marks, dimLine: { a: a1, b: b1 }, textAnchor }
    }

    if (kind === 'radial') {
      const anchor = this.wasmScene.annotation_anchor_point(id, 0)
      const leaderDir = this.wasmScene.annotation_leader_dir(id)
      const curve = this.wasmScene.annotation_curve(id)
      const radialKind = this.wasmScene.annotation_radial_kind(id)
      if (anchor === undefined || leaderDir === undefined || curve === undefined || radialKind === undefined) {
        return null
      }
      const anchorV: V3 = [anchor[0], anchor[1], anchor[2]]
      const center: V3 = [curve[0], curve[1], curve[2]]
      const radius = curve[3]
      const planeNormal: V3 = [curve[7], curve[8], curve[9]]
      const kindWord: 'radius' | 'diameter' = radialKind === 'diameter' ? 'diameter' : 'radius'
      const end: V3 = [anchorV[0] + leaderDir[0], anchorV[1] + leaderDir[1], anchorV[2] + leaderDir[2]]

      // dimensions-playtest2.md §4: the drawn geometry must SHOW the
      // measurement — centre-to-rim for a radius, rim-to-rim through the
      // centre for a diameter — not just `anchor -> leaderDir` (the old
      // bug: a plain leader stub that never touched the centre at all).
      const fixed: number[] = []
      const arrows: AnnotationArrow[] = []
      const marks: AnnotationScreenMarks = { overshoots: [], ticks: [] }
      const geo = buildRadialGeometry(center, anchorV, kindWord)
      fixed.push(
        geo.measured[0][0], geo.measured[0][1], geo.measured[0][2],
        geo.measured[1][0], geo.measured[1][1], geo.measured[1][2],
      )
      // The leader, continuing outward from the rim anchor to the label.
      fixed.push(anchorV[0], anchorV[1], anchorV[2], end[0], end[1], end[2])

      const measuredLen = Math.hypot(
        geo.measured[1][0] - geo.measured[0][0],
        geo.measured[1][1] - geo.measured[0][1],
        geo.measured[1][2] - geo.measured[0][2],
      )
      if (measuredLen > 1e-9) {
        const towardFar: V3 = [
          (geo.farEnd[0] - anchorV[0]) / measuredLen,
          (geo.farEnd[1] - anchorV[1]) / measuredLen,
          (geo.farEnd[2] - anchorV[2]) / measuredLen,
        ]
        const perp = normalizeV3(crossV3(planeNormal, towardFar))
        if (perp !== null) {
          // Arrowhead at the rim end (both kinds: "Arrowhead at the rim
          // end" for Radius, one of "arrowheads at both ends" for Diameter).
          const maxLen = arrowMaxLength(measuredLen, kindWord === 'diameter' ? 2 : 1)
          arrows.push({ tip: anchorV, dir: towardFar, perp, maxLen })
          if (kindWord === 'diameter') {
            // The far end is ALSO a rim point for a diameter.
            arrows.push({ tip: geo.farEnd, dir: [-towardFar[0], -towardFar[1], -towardFar[2]], perp, maxLen })
          }
        }
      }
      if (kindWord === 'radius') {
        // "A small centre cross/tick" — Diameter has no single centre
        // endpoint to mark (the measured run passes THROUGH the centre
        // rather than terminating there).
        marks.ticks.push({ center, normal: planeNormal, maxHalf: Math.min(CENTER_TICK_HALF, radius * ANNOTATION_CENTER_TICK_RADIUS_FRAC) })
      }

      const value = kindWord === 'diameter' ? radius * 2 : radius
      // oxlint-disable-next-line lingui/no-unlocalized-strings -- dimension notation symbols (diameter sign, R), not words
      const prefix = kindWord === 'diameter' ? 'Ø ' : 'R '
      const override = this.wasmScene.annotation_text_override(id)
      const label = override ?? `${prefix}${this.env.formatLength(value)}`
      // Radial label alignment: the leader segment's own direction, in the
      // curve's own plane (dimensions-text.md Finding 2) — `null` for a
      // degenerate (zero-length) leader, which falls back to billboarding.
      const leaderLen = Math.hypot(leaderDir[0], leaderDir[1], leaderDir[2])
      const orient =
        leaderLen > 1e-9
          ? { alignDir: [leaderDir[0] / leaderLen, leaderDir[1] / leaderLen, leaderDir[2] / leaderLen] as V3, planeNormal }
          : null
      // No `dimLine`: the radial label already sits PAST the end of the
      // leader (like SketchUp's own radial dimensions), not centered on top
      // of a line — there is no "runs through the label" defect to fix here
      // (see `AnnotationRenderInfo.dimLine`'s doc comment).
      return { detached, label, orient, fixed, arrows, marks, dimLine: null, textAnchor: end }
    }

    // 'leader' — stays billboarded (docs/design/dimensions-text.md), so no
    // in-plane orientation basis, and no `dimLine` (same reasoning as radial
    // above: the label sits at the leader's tip, not its midpoint).
    const anchor = this.wasmScene.annotation_anchor_point(id, 0)
    const offset = this.wasmScene.annotation_offset(id)
    if (anchor === undefined || offset === undefined) return null
    const end: V3 = [anchor[0] + offset[0], anchor[1] + offset[1], anchor[2] + offset[2]]
    const fixed = [anchor[0], anchor[1], anchor[2], end[0], end[1], end[2]]
    const label = this.wasmScene.annotation_text(id) ?? ''
    return { detached, label, orient: null, fixed, arrows: [], marks: { overshoots: [], ticks: [] }, dimLine: null, textAnchor: end }
  }

  /** (Re)build one of the three merged annotation fat-line batches (`which`)
   * from a flat positions array, disposing whatever was there before —
   * shared by the structural rebuild (`refreshAnnotations`, camera-
   * independent) and the per-frame rebuild (`updateAnnotationBillboards`,
   * gap-laid-out). `depthTest: true` throughout (dimensions-playtest2.md §1
   * — findings 2/3: annotations are ordinary depth-tested ink now, not a
   * permanent overlay); `polygonOffset` explicitly zero at
   * `DEPTH_BIAS.ANNOTATION` — deliberately carrying no bias of its own,
   * leaving a coincident FACE's own recession to win the tie, after both an
   * uncapped `polygonOffset` and a world-space camera-ward nudge (and then a
   * modest, nonzero `polygonOffset`) were each measured leaking past a
   * genuinely nearer real occluder (see `depthPolicy.ts`'s "Dimension/
   * leader-text annotations" note for the full history and measurements). */
  private _installAnnotationLineBatch(
    which: 'normal' | 'detached' | 'highlight',
    positions: number[],
    color: number,
  ): void {
    const current =
      which === 'normal' ? this.annotationLines : which === 'detached' ? this.annotationLinesDetached : this.annotationHighlight
    if (current !== null) {
      this.annotationsGroup.remove(current)
      this.fatLines.disposeSegments(current)
    }
    let next: LineSegments2 | null = null
    if (positions.length > 0) {
      const widthPx = which === 'highlight' ? ANNOTATION_LINE_WIDTH_PX + 1 : ANNOTATION_LINE_WIDTH_PX
      const renderOrder =
        which === 'normal'
          ? ANNOTATION_LINE_RENDER_ORDER
          : which === 'detached'
            ? ANNOTATION_LINE_DETACHED_RENDER_ORDER
            : ANNOTATION_HIGHLIGHT_RENDER_ORDER
      next = this.fatLines.makeSegments(new Float32Array(positions), {
        color,
        widthPx,
        depthTest: true,
        renderOrder,
        depthBias: DEPTH_BIAS.ANNOTATION,
      })
      this.annotationsGroup.add(next)
    }
    if (which === 'normal') this.annotationLines = next
    else if (which === 'detached') this.annotationLinesDetached = next
    else this.annotationHighlight = next
  }

  /** Structural (camera-independent) rebuild of the normal/detached merged
   * batches straight from `annotationBase` — a LINEAR dimension's line is
   * drawn whole (unbroken) here; `updateAnnotationBillboards` (every render
   * frame) is what lays out the real §2 gap once a camera is available. */
  private _rebuildAnnotationLineBatches(): void {
    const normalPositions: number[] = []
    const detachedPositions: number[] = []
    for (const info of this.annotationBase.values()) {
      const bucket = info.detached ? detachedPositions : normalPositions
      bucket.push(...info.fixed)
      if (info.dimLine !== null) {
        bucket.push(
          info.dimLine.a[0], info.dimLine.a[1], info.dimLine.a[2],
          info.dimLine.b[0], info.dimLine.b[1], info.dimLine.b[2],
        )
      }
    }
    this._installAnnotationLineBatch('normal', normalPositions, ANNOTATION_COLOR.dark)
    this._installAnnotationLineBatch('detached', detachedPositions, ANNOTATION_WARNING_COLOR.dark)
  }

  /** Dispose all three annotation line batches outright (normal + detached +
   * highlight) — the full-scene teardown path (`dispose()`) wants this; the
   * ordinary refresh/frame paths always rebuild instead of merely clearing. */
  private _clearAnnotationLines(): void {
    this._installAnnotationLineBatch('normal', [], ANNOTATION_COLOR.dark)
    this._installAnnotationLineBatch('detached', [], ANNOTATION_WARNING_COLOR.dark)
    this._installAnnotationLineBatch('highlight', [], EDGE_COLOR_SELECTED)
  }

  /** Mark `ids` as the selected annotations and redraw their bright
   * overlay; an empty list clears it. The caller schedules the render. */
  setSelectedAnnotations(ids: readonly bigint[]): void {
    this.selectedAnnotationIds = new Set(ids)
    this._rebuildAnnotationHighlight()
  }

  /** The current world-space position of `id`'s text billboard (its
   * measurement/leader label), or `null` if `id` isn't live/rendered. The
   * double-click-to-edit gesture projects this to screen coordinates to
   * position the in-viewport text editor exactly at the label. */
  annotationTextWorldPosition(id: bigint): [number, number, number] | null {
    const billboard = this.annotationBillboards.get(id)
    if (billboard === undefined) return null
    const p = billboard.mesh.position
    return [p.x, p.y, p.z]
  }

  /** The rendered label text for `id` — the app-computed measurement (via
   * `env.formatLength`) or `text_override` when set —
   * or `null` if `id` isn't live/rendered. Test/E2E observe-only surface
   * (mirrors `getSectionState`'s role for the section plane): proves a unit
   * change actually re-labels a dimension without needing to read the
   * rasterized canvas texture. */
  annotationLabelText(id: bigint): string | null {
    return this.annotationBase.get(id)?.label ?? null
  }

  /** (Re)build the bright overlay for the selected annotations, straight from
   * `annotationBase` (camera-independent — the per-frame path in
   * `updateAnnotationBillboards` overwrites this with the gap-laid-out +
   * biased version on the very next frame, same one-frame-nicety-gap
   * tradeoff as `refreshAnnotations`' own initial paint). */
  private _rebuildAnnotationHighlight(): void {
    const positions: number[] = []
    for (const [id, info] of this.annotationBase) {
      if (!this._annotationHighlighted(id)) continue
      for (const v of info.fixed) positions.push(v)
      if (info.dimLine !== null) {
        positions.push(info.dimLine.a[0], info.dimLine.a[1], info.dimLine.a[2], info.dimLine.b[0], info.dimLine.b[1], info.dimLine.b[2])
      }
    }
    this._installAnnotationLineBatch('highlight', positions, EDGE_COLOR_SELECTED)
  }

  /** Whether annotation `id` draws in the highlight: selected, or under the
   *  hover highlight (`setHoverHighlight`). */
  private _annotationHighlighted(id: bigint): boolean {
    return this.selectedAnnotationIds.has(id) || (this.hover?.annotation ?? null) === id
  }

  /**
   * Per-frame annotation upkeep — the camera-dependent half of annotation
   * rendering (see this section's opening comment): lays out each LINEAR
   * dimension's line/label gap around its CURRENT on-screen label size
   * (dimensions-playtest2.md §2 — the depth bias itself, §1, is now a
   * constant `polygonOffset` on the annotation materials, not something this
   * per-frame pass computes), orients every text quad (in-plane + aligned
   * for a linear/radial dimension label, dimensions-text.md Finding 2;
   * camera-facing billboard for leader text), holds it at a constant
   * on-screen glyph size (`TextBillboard.update`, Finding 1), and keeps
   * colors current for `theme`. Rebuilds the merged line batches from
   * scratch every call — annotation counts are small (see this section's
   * opening comment) — so this should only run when the camera (or
   * document) actually changed, exactly like the render loop's own
   * `changed || needsRender` gate already ensures. Call once per render
   * frame, mirroring `updateGuideDashScale`.
   */
  updateAnnotationBillboards(
    camera: THREE.Camera,
    viewportWidth: number,
    viewportHeight: number,
    theme: 'light' | 'dark',
    opts?: { /** Raster density override — a print pass passes its dpi/96 so labels are crisp at page resolution. */ dpr?: number },
  ): void {
    const normalColor = ANNOTATION_COLOR[theme]
    const warningColor = ANNOTATION_WARNING_COLOR[theme]
    if (this.annotationBase.size === 0) return
    const dpr = opts?.dpr ?? (typeof window !== 'undefined' ? window.devicePixelRatio || 1 : 1)

    const normalPositions: number[] = []
    const detachedPositions: number[] = []
    const highlightPositions: number[] = []

    for (const [id, info] of this.annotationBase) {
      const billboard = this.annotationBillboards.get(id)
      if (billboard === undefined) continue
      const color = info.detached ? warningColor : normalColor

      // Provisional (pre-gap-layout) position so `setContent`/`worldSize`
      // measure at roughly the right camera distance — the §2 layout below
      // may move this a little (the "outside" case), a same-order-of-
      // magnitude correction that doesn't cross a zoom-tier boundary.
      billboard.mesh.position.set(info.textAnchor[0], info.textAnchor[1], info.textAnchor[2])
      const provisionalDist = camera.position.distanceTo(billboard.mesh.position)
      billboard.setContent(info.label, color, dpr, provisionalDist)

      let finalTextAnchor: V3 = info.textAnchor
      if (info.orient !== null && info.dimLine === null) {
        // Radial label: the quad sits just past the leader's end, not
        // centered on it (which ran the leader through the text).
        const size = billboard.worldSize(camera, viewportHeight)
        if (size !== null) {
          const push = size.width / 2 + LINE_BREAK_PADDING_FRAC * size.height
          const d = info.orient.alignDir
          finalTextAnchor = [info.textAnchor[0] + d[0] * push, info.textAnchor[1] + d[1] * push, info.textAnchor[2] + d[2] * push]
        }
      }
      const dimSegments: number[] = []
      if (info.dimLine !== null) {
        const { a, b } = info.dimLine
        const dir: V3 = [b[0] - a[0], b[1] - a[1], b[2] - a[2]]
        const lineLen = Math.hypot(dir[0], dir[1], dir[2])
        const size = billboard.worldSize(camera, viewportHeight)
        if (size !== null && lineLen > 1e-9) {
          const unit: V3 = [dir[0] / lineLen, dir[1] / lineLen, dir[2] / lineLen]
          const chosenEnd = pickOutsideEnd(
            camera,
            new THREE.Vector3(a[0], a[1], a[2]),
            new THREE.Vector3(b[0], b[1], b[2]),
            viewportWidth,
            viewportHeight,
          )
          const layout = computeLineLabelLayout(lineLen, size.width, size.height, (end) => (end === chosenEnd ? 1 : 0))
          if (layout.mode === 'broken') {
            const gapStart: V3 = [a[0] + unit[0] * layout.gapStart, a[1] + unit[1] * layout.gapStart, a[2] + unit[2] * layout.gapStart]
            const gapEnd: V3 = [a[0] + unit[0] * layout.gapEnd, a[1] + unit[1] * layout.gapEnd, a[2] + unit[2] * layout.gapEnd]
            dimSegments.push(a[0], a[1], a[2], gapStart[0], gapStart[1], gapStart[2])
            dimSegments.push(gapEnd[0], gapEnd[1], gapEnd[2], b[0], b[1], b[2])
          } else {
            // Whole line, label pushed outside one end with a short tail
            // toward it (SketchUp's "too small for its text" convention).
            dimSegments.push(a[0], a[1], a[2], b[0], b[1], b[2])
            const labelPt: V3 = [
              a[0] + unit[0] * layout.labelCenterT, a[1] + unit[1] * layout.labelCenterT, a[2] + unit[2] * layout.labelCenterT,
            ]
            const endPt = layout.end === 1 ? b : a
            // The tail stops at the label's near edge, never runs through
            // the text itself.
            const edgeT = layout.end === 1 ? layout.labelCenterT - size.width / 2 : layout.labelCenterT + size.width / 2
            const tailPt: V3 = [a[0] + unit[0] * edgeT, a[1] + unit[1] * edgeT, a[2] + unit[2] * edgeT]
            dimSegments.push(endPt[0], endPt[1], endPt[2], tailPt[0], tailPt[1], tailPt[2])
            finalTextAnchor = labelPt
          }
        } else {
          // Degenerate zero-length line, or no rasterized label size yet —
          // draw the line whole rather than guessing at a gap.
          dimSegments.push(a[0], a[1], a[2], b[0], b[1], b[2])
        }
      }

      // Arrowheads at a constant screen size (tied to the label text),
      // capped to the line; evaluated at each tip's own depth.
      const arrowSegments: number[] = []
      for (const arrow of info.arrows) {
        const wpp = cameraWorldPerPixelAt(camera, arrow.tip, viewportHeight)
        const arrowLen = arrowWorldLength(ANNOTATION_ARROW_LEN_PX, wpp, arrow.maxLen)
        if (arrowLen > 0) pushArrowChevron(arrowSegments, arrow.tip, arrow.dir, arrow.perp, arrowLen, arrowLen * ANNOTATION_ARROW_WIDTH_FRAC)
      }

      for (const o of info.marks.overshoots) {
        const len = arrowWorldLength(ANNOTATION_OVERSHOOT_PX, cameraWorldPerPixelAt(camera, o.from, viewportHeight), o.maxLen)
        if (len > 0) arrowSegments.push(o.from[0], o.from[1], o.from[2], o.from[0] + o.dir[0] * len, o.from[1] + o.dir[1] * len, o.from[2] + o.dir[2] * len)
      }
      for (const t of info.marks.ticks) {
        const half = arrowWorldLength(ANNOTATION_CENTER_TICK_PX, cameraWorldPerPixelAt(camera, t.center, viewportHeight), t.maxHalf)
        if (half > 0) pushCenterTick(arrowSegments, t.center, t.normal, half)
      }

      const bucket = info.detached ? detachedPositions : normalPositions
      bucket.push(...info.fixed)
      bucket.push(...dimSegments)
      bucket.push(...arrowSegments)

      billboard.mesh.position.set(finalTextAnchor[0], finalTextAnchor[1], finalTextAnchor[2])

      let faceQuaternion: THREE.Quaternion | undefined
      if (info.orient !== null) {
        // Persist the readability flip decision per-annotation across
        // frames — `inlineTextQuaternion`'s edge-on guard (the baseline
        // viewed screen-on) falls back to this instead of guessing, so the
        // label doesn't oscillate; a never-seen id defaults to un-flipped.
        const previousFlipped = this.annotationFlipState.get(id) ?? false
        const oriented = inlineTextQuaternion(
          new THREE.Vector3(info.orient.alignDir[0], info.orient.alignDir[1], info.orient.alignDir[2]),
          new THREE.Vector3(info.orient.planeNormal[0], info.orient.planeNormal[1], info.orient.planeNormal[2]),
          camera,
          billboard.mesh.position,
          previousFlipped,
        )
        this.annotationFlipState.set(id, oriented.flipped)
        faceQuaternion = oriented.quaternion
      }
      billboard.update(camera, viewportHeight, faceQuaternion)

      if (this._annotationHighlighted(id)) {
        for (const v of info.fixed) highlightPositions.push(v)
        for (const v of dimSegments) highlightPositions.push(v)
        for (const v of arrowSegments) highlightPositions.push(v)
      }
    }

    this._installAnnotationLineBatch('normal', normalPositions, normalColor)
    this._installAnnotationLineBatch('detached', detachedPositions, warningColor)
    if (this.selectedAnnotationIds.size > 0 || (this.hover?.annotation ?? null) !== null) {
      this._installAnnotationLineBatch('highlight', highlightPositions, EDGE_COLOR_SELECTED)
    }
  }

  /**
   * Keep the dashed guide lines at a constant on-screen dash/gap size
   * regardless of zoom (mirrors CueLayer's screen-constant cursor and the
   * origin axes' own dashed negative halves — Viewport.tsx's
   * `clampOriginAxes`). `worldPerPixel` is the active projection's current
   * world-per-pixel value (`CameraRig.worldPerPixel`), already dispatching
   * perspective vs. parallel projection on the caller's side — this method
   * stays projection-agnostic. Call once per frame from the render loop;
   * cheap and a no-op when there are no line guides.
   */
  updateGuideDashScale(worldPerPixel: number): void {
    if (this.guideLines === null) return
    const { dashSize, gapSize } = axisDashGapWorldFromWorldPerPixel(
      GUIDE_DASH_SCREEN_PX,
      GUIDE_GAP_SCREEN_PX,
      worldPerPixel,
      GUIDE_DASH_MIN_WORLD,
    )
    // Skip sub-1% changes (static camera) so we don't churn the material every
    // frame; on a real change, bump needsUpdate so three.js re-uploads the dash
    // uniforms (a property change alone isn't reliably picked up; the program
    // cache key is unchanged so this does NOT recompile the shader). Both
    // sizes derive from the same `worldPerPixel`, so checking `dashSize` alone
    // is enough to catch a real change in either.
    if (
      this.lastGuideDashSize > 0 &&
      Math.abs(dashSize - this.lastGuideDashSize) < this.lastGuideDashSize * 0.01
    ) {
      return
    }
    this.lastGuideDashSize = dashSize
    const mat = this.guideLines.material as THREE.LineDashedMaterial
    mat.dashSize = dashSize
    mat.gapSize = gapSize
    mat.needsUpdate = true
  }

  /**
   * Size every line guide to the view: each is drawn as a stretch of its line
   * centred on the point nearest `view.focus` (the orbit target) and reaching
   * `GUIDE_VIEW_SPAN` viewport-lengths either side of it, so a guide spans
   * the screen without the extreme endpoints that wreck depth ordering on the
   * face it lies on (see guideWindow.ts). A guide running at a shallow angle
   * to the view direction needs proportionally more line to cross the
   * screen, and in perspective one deeper than the focus needs more again
   * (the screen covers more world there), so each guide's reach is scaled by
   * both. Call once per frame, next to `updateGuideDashScale`; rewrites
   * buffers only when a window moves.
   */
  updateGuideExtents(view: GuideView): void {
    if (this.guideLines === null) return
    const base = view.spanAtFocus * GUIDE_VIEW_SPAN
    const [fx, fy, fz] = view.focus
    const focusDepth =
      (fx - view.eye[0]) * view.dir[0] + (fy - view.eye[1]) * view.dir[1] + (fz - view.eye[2]) * view.dir[2]
    const reachView = { eye: view.eye, dir: view.dir, focusDepth, perspective: view.perspective }
    let changed = false
    this.guideDefs.forEach((def, i) => {
      const [ox, oy, oz] = def.o
      const [dx, dy, dz] = def.d
      const t = (fx - ox) * dx + (fy - oy) * dy + (fz - oz) * dz
      const reach = guideReach(base, def.d, [ox + dx * t, oy + dy * t, oz + dz * t], reachView)
      const win = windowFor(t, reach, def.win)
      if (win === def.win) return
      def.win = win
      this._writeGuideWindow(i, win)
      changed = true
    })
    if (!changed) return
    const geo = this.guideLines.geometry
    geo.getAttribute('position').needsUpdate = true
    geo.getAttribute('lineDistance').needsUpdate = true
  }

  /** Write guide `i`'s drawn stretch into the position and dash-phase buffers. */
  private _writeGuideWindow(i: number, win: GuideWindow): void {
    const geo = this.guideLines!.geometry
    const pos = geo.getAttribute('position').array as Float32Array
    const dist = geo.getAttribute('lineDistance').array as Float32Array
    const { o, d, lo, hi } = this.guideDefs[i]
    // Never draw past the guide's own ends. A segment is drawn whole, so a
    // short one off to one side of the focus still shows; a window that
    // misses a ray collapses to a point on it so nothing shows.
    const span = stretchToUse(win.center - win.half, win.center + win.half, lo, hi)
    const t0 = span !== null ? span[0] : Math.min(Math.max(win.center, lo), hi)
    const t1 = span !== null ? span[1] : t0
    pos.set([o[0] + d[0] * t0, o[1] + d[1] * t0, o[2] + d[2] * t0, o[0] + d[0] * t1, o[1] + d[1] * t1, o[2] + d[2] * t1], i * 6)
    dist[i * 2] = t0
    dist[i * 2 + 1] = t1
  }

  /**
   * Highlight exactly the given objects (orange edges, brighter faces) and
   * restore any others to normal colors. Ids that match no object group (e.g. a
   * selected sketch) are simply ignored. Pass `[]` to clear the highlight.
   */
  setSelected(objectIds: bigint[]): void {
    const next = new Set(objectIds)
    // Restore objects that are no longer selected.
    for (const id of this.selectedObjectIds) {
      if (!next.has(id)) {
        this._applyObjectColors(id, false)
      }
    }
    // Highlight the current selection.
    for (const id of objectIds) {
      this._applyObjectColors(id, true)
    }
    this.selectedObjectIds = [...objectIds]
  }

  /**
   * Highlight exactly the given instances (orange edges). Selection is
   * per-instance state, so selected placements materialize out of their
   * batches; deselected ones restore (the orange goes with the group).
   * Pass `[]` to clear the instance highlight.
   */
  setSelectedInstances(instanceIds: bigint[]): void {
    this.selectedInstanceIds = [...instanceIds]
    this._syncMaterialized()
    // Instances materialized for another reason (isolation-lit, preview)
    // still need their edge color to track selection membership.
    for (const id of this.instanceGroups.keys()) {
      this._applyInstanceColors(id, this.selectedInstanceIds.includes(id))
    }
  }

  /** Highlight selected definition members in the placement currently being
   * edited. Member solids do not have world object groups; their edge lines
   * live under the materialized instance group. */
  setSelectedInstanceMembers(instance: bigint | null, memberIds: bigint[]): void {
    const previous = this.selectedMemberInstance
    this.selectedMemberInstance = instance
    this.selectedMemberIds = [...memberIds]
    if (previous !== null && previous !== instance) {
      this._applyInstanceMemberColors(previous)
    }
    this._syncMaterialized()
    if (instance !== null) {
      this._applyInstanceMemberColors(instance)
    }
  }

  /**
   * Highlight exactly the given sketches as a bright overlay drawn on
   * top of the normal sketch-line color, mirroring `setSelectedGuides`'
   * "separate overlay object" approach rather than recoloring the merged
   * per-sketch-agnostic `sketchLines` buffer in place. Pass `[]` to clear.
   */
  setSelectedSketches(sketchIds: bigint[]): void {
    this.selectedSketchIds = [...sketchIds]
    this._rebuildSketchHighlight()
  }

  setSelectedSketchInstance(instance: bigint | null): void {
    if (this.selectedSketchInstance === instance) return
    this.selectedSketchInstance = instance
    this._rebuildSketchHighlight()
  }

  /** (Re)build the bright overlay for the selected sketches — solid lines in
   * the selection color, drawn on top so a selected sketch reads as picked
   * over the normal blue. Cleared if nothing is selected or all selected
   * sketches are gone (e.g. deleted). */
  private _rebuildSketchHighlight(): void {
    if (this.sketchHighlight !== null) {
      this.fatLines.disposeSegments(this.sketchHighlight)
      this.sketchGroup.remove(this.sketchHighlight)
      this.sketchHighlight = null
    }
    if (this.selectedSketchIds.length === 0) return

    const positions = this._sketchLinePositions(this.selectedSketchIds, this.selectedSketchInstance)
    if (positions.length === 0) return

    // Fat line (LineSegments2), like the base sketch lines — a plain
    // THREE.LineSegments/LineBasicMaterial ignores `linewidth` on WebGL and
    // renders 1px, which is thinner than the 2.2px fat sketch lines it's
    // meant to highlight and reads as nearly invisible. The fat-line registry
    // (makeFatSegments + updateFatLineResolutions on resize) keeps it sized.
    this.sketchHighlight = this.fatLines.makeSegments(new Float32Array(positions), {
      color: EDGE_COLOR_SELECTED,
      widthPx: SKETCH_HIGHLIGHT_WIDTH_PX,
      depthTest: false,
    })
    this.sketchHighlight.renderOrder = 999
    this.sketchGroup.add(this.sketchHighlight)
  }

  /** World line positions of the given sketches; `instance`'s pose maps
   * definition-owned sketch geometry into world space (null: world sketches).
   * A stale or deleted handle simply contributes nothing. */
  private _sketchLinePositions(sketchIds: readonly bigint[], instance: bigint | null): number[] {
    const positions: number[] = []
    const pose = instance !== null ? this.wasmScene.instance_pose(instance) : undefined
    for (const id of sketchIds) {
      let lines: Float32Array | number[]
      try {
        lines = this.wasmScene.sketch_lines(id)
      } catch {
        continue
      }
      for (let i = 0; i + 2 < lines.length; i += 3) {
        const x = lines[i], y = lines[i + 1], z = lines[i + 2]
        if (pose === undefined) {
          positions.push(x, y, z)
        } else {
          positions.push(
            pose[0] * x + pose[1] * y + pose[2] * z + pose[3],
            pose[4] * x + pose[5] * y + pose[6] * z + pose[7],
            pose[8] * x + pose[9] * y + pose[10] * z + pose[11],
          )
        }
      }
    }
    return positions
  }

  /** The hover highlight shown now (`setHoverHighlight`), null when none. */
  getHoverHighlight(): HoverHighlight | null {
    return this.hover
  }

  /**
   * Highlight what a click would pick up — the transform tools' hover
   * (Move/Rotate/Scale with nothing selected), SketchUp's pre-selection
   * highlight. It looks exactly like the selection highlight would once the
   * click selects it, but it is a separate overlay: the selection state,
   * instance batching, and materialization are untouched. A solid's edges are
   * redrawn in the selection color over its own edges (same positions, same
   * depth, drawn later); sketches, drawn shapes, and guides get the same
   * on-top overlay their selection uses. `null` clears it. Ids that no longer
   * render are skipped. The caller schedules the render.
   */
  setHoverHighlight(hover: HoverHighlight | null): void {
    const annotationBefore = this.hover?.annotation ?? null
    this.hover = hover
    this._rebuildHoverHighlight()
    if ((hover?.annotation ?? null) !== annotationBefore) this._rebuildAnnotationHighlight()
  }

  private _clearHoverHighlight(): void {
    for (const child of [...this.hoverGroup.children]) {
      if (child instanceof LineSegments2) {
        this.fatLines.disposeSegments(child)
      } else if (child instanceof THREE.LineSegments) {
        child.geometry.dispose()
        if (child.material !== this.hoverEdgeMaterial) (child.material as THREE.Material).dispose()
      }
      this.hoverGroup.remove(child)
    }
    this.hoverEdgeMaterial?.dispose()
    this.hoverEdgeMaterial = null
  }

  private _rebuildHoverHighlight(): void {
    this._clearHoverHighlight()
    const hover = this.hover
    if (hover === null) return

    const plane = this.sectionClipPlane
    const edgeMaterial = new THREE.LineBasicMaterial({
      color: EDGE_COLOR_SELECTED,
      clippingPlanes: plane !== null ? [plane] : null,
    })
    this.hoverEdgeMaterial = edgeMaterial
    const addEdges = (positions: ArrayLike<number>, matrixWorld: THREE.Matrix4): void => {
      if (positions.length === 0) return
      const geo = new THREE.BufferGeometry()
      geo.setAttribute('position', new THREE.BufferAttribute(positions as Float32Array, 3))
      const lines = new THREE.LineSegments(geo, edgeMaterial)
      lines.matrixAutoUpdate = false
      lines.matrix.copy(matrixWorld)
      lines.matrixWorldNeedsUpdate = true
      // Same positions and depth as the object's own edges: drawn after them,
      // the default less-or-equal depth test lets the overlay win.
      lines.renderOrder = 1
      this.hoverGroup.add(lines)
    }

    for (const id of hover.objects) {
      const g = this.objectGroups.get(id)
      if (g === undefined || !g.group.visible) continue
      g.edgesLines.updateWorldMatrix(true, false)
      addEdges(g.edgesLines.geometry.getAttribute('position').array, g.edgesLines.matrixWorld)
    }
    this.instancesGroup.updateWorldMatrix(true, false)
    const addPlacements = (instanceId: bigint, only: ReadonlySet<bigint> | null): void => {
      const rec = this.instanceRecords.get(instanceId)
      if (rec === undefined || this.hiddenInstanceIds.has(instanceId)) return
      for (const placement of rec.placements) {
        if (!placement.shown) continue
        if (only !== null && !only.has(placement.memberId)) continue
        const world = new THREE.Matrix4()
          .multiplyMatrices(this.instancesGroup.matrixWorld, rec.matrix)
          .multiply(placement.localMatrix)
        addEdges(this._getMemberGeometry(placement.memberId, placement.inherited).edgePositions, world)
      }
    }
    for (const id of hover.instances) addPlacements(id, null)
    if (hover.member !== null) addPlacements(hover.member.instance, new Set(hover.member.memberIds))

    const addOnTop = (positions: ArrayLike<number>): void => {
      if (positions.length === 0) return
      const lines = this.fatLines.makeSegments(new Float32Array(positions), {
        color: EDGE_COLOR_SELECTED,
        widthPx: SKETCH_HIGHLIGHT_WIDTH_PX,
        depthTest: false,
      })
      lines.renderOrder = 999
      this.hoverGroup.add(lines)
    }
    if (hover.sketches.length > 0) addOnTop(this._sketchLinePositions(hover.sketches, hover.sketchInstance))
    addOnTop(hover.draftSegments)

    if (hover.guide !== null) {
      const kind = this.wasmScene.guide_kind?.(hover.guide)
      const geometry = this.wasmScene.guide_geometry?.(hover.guide)
      const pts = kind !== undefined && geometry !== undefined ? guideOverlayPositions(kind, geometry) : null
      if (pts !== null) {
        const geo = new THREE.BufferGeometry()
        geo.setAttribute('position', new THREE.BufferAttribute(new Float32Array(pts), 3))
        const lines = new THREE.LineSegments(geo, new THREE.LineBasicMaterial({ color: EDGE_COLOR_SELECTED, depthTest: false }))
        lines.renderOrder = 999
        lines.visible = this.guidesGroup.visible
        this.hoverGroup.add(lines)
      }
    }
  }

  /**
   * Set the active isolation lit set, or null for top level (nothing dimmed).
   * `lit` is a Set of leaf object ids that stay fully bright; all other objects
   * and all sketches dim. Idempotent; safe to call with the current value.
   *
   * `litInstances` is a parallel set for instance ids (null = no restriction).
   */
  setActiveContext(lit: Set<bigint> | null, litInstances: Set<bigint> | null = null): void {
    this.activeLitSet = lit
    this.activeLitInstanceSet = litInstances
    // Lit instances need per-instance opacity — materialize them; formerly
    // lit ones restore to their batch.
    this._syncMaterialized()
    this._applyIsolation()
  }

  /** The lit sets `setActiveContext` was last given (both `null` at top level). */
  getContextLit(): { objects: ReadonlySet<bigint> | null; instances: ReadonlySet<bigint> | null } {
    return { objects: this.activeLitSet, instances: this.activeLitInstanceSet }
  }

  /**
   * While View ▸ Hide Rest of Model hides something, the hidden sets without
   * it — what a print pass draws instead; `null` otherwise. The hiding itself
   * arrives through `setHidden` with everything else.
   */
  setRestBaseHidden(base: { objects: Iterable<bigint>; instances: Iterable<bigint> } | null): void {
    this.restBaseHidden = base === null ? null : { objects: new Set(base.objects), instances: new Set(base.instances) }
  }

  /**
   * Re-apply the current isolation fade with today's theme-tuned dim
   * opacity (`_dimOpacity`) — call after a LIVE theme change (Settings >
   * Theme, mid-session) so a context already active when the toggle fires
   * picks up the other theme's constant immediately, exactly like the clear
   * color / light rig / grid colors the same theme-change handler already
   * refreshes. A no-op visually when no context is active (every dim write
   * below only takes effect where `dimmed`/`isLit` says so).
   */
  refreshThemeDependentIsolation(): void {
    this._applyIsolation()
  }

  /**
   * Update the hidden set and apply visibility. Hidden objects are invisible and
   * non-pickable (Viewport filters them out of pick results). Call after every
   * hiddenKeys change in App.
   *
   * A hide/reveal changes exactly what `sectionWidgetCoverage()` walks
   * (`expandByVisibleObject` prunes any `visible === false` subtree), so it
   * changes the widget's required coverage every bit as much as adding or
   * removing geometry does — re-size here too (D1 staleness fix; adversarial
   * review finding: this call was the one geometry/visibility-bounds-
   * changing seam that didn't, leaving the widget under-sized after
   * revealing a previously-hidden object outside its current coverage).
   */
  setHidden(hiddenObjectIds: bigint[], hiddenInstanceIds: bigint[]): void {
    this.hiddenObjectIds = new Set(hiddenObjectIds)
    this.hiddenInstanceIds = new Set(hiddenInstanceIds)
    this._applyHidden()
    // A tag's visibility may have changed under an annotation.
    this.refreshAnnotations()
    if (this.isolationFade !== null && this.healthOverlay !== null) this._rebuildHealthRims()
    this._resizeSectionWidget()
  }

  /**
   * View-only isolation's faded context: the objects and instance members that
   * stay drawn at `ISOLATION_FADE_OPACITY` although they are in the hidden
   * sets (so they are neither picked nor snapped to). Call it BEFORE the
   * matching `setHidden`, or after — either order lands in the same state.
   * `null` ends isolation's fade. Not a document concept.
   */
  setIsolationFade(
    fade: IsolationFade | null,
    baseHidden?: { objects: Iterable<bigint>; instances: Iterable<bigint> },
  ): void {
    this.isolationFade = fade
    this.isolationBaseHidden =
      fade === null || baseHidden === undefined
        ? null
        : { objects: new Set(baseHidden.objects), instances: new Set(baseHidden.instances) }
    this._syncMaterialized()
    this._applyIsolation()
    this._applyHidden()
    // The rim overlay skips what isolation hides.
    if (this.healthOverlay !== null) this._rebuildHealthRims()
    this._resizeSectionWidget()
  }

  /**
   * `setHidden`'s opt-in animated sibling — Shop Mode's isolate fade
   * (design_handoff_shop_mode/README.md §4: "Other parts fade to opacity 0
   * over 240ms ease... Un-isolate... fades back IN symmetric"). Every OTHER
   * caller keeps calling plain `setHidden` (byte-identical, unanimated); the
   * editor never calls this method at all.
   *
   * Picking/inference visibility (`hiddenObjectIds`/`hiddenInstanceIds`
   * themselves, and everything downstream of them — `_resizeSectionWidget`,
   * `_refreshSlots`' batch-slot suppression) flips to the FINAL state
   * immediately, same as `setHidden`; only the RENDERED opacity animates —
   * an object mid-fade-out is already unselectable, and one mid-fade-in is
   * already selectable, matching how a real hide/reveal already behaves
   * during its instant frame.
   *
   * Only plain objects and ALREADY-MATERIALIZED instances (`objectGroups`/
   * `instanceGroups` — each has its own unique, never-shared material array;
   * see `_buildMaterialArray`'s doc comment) fade individually. A still-
   * BATCHED instance shares one `InstancedMesh` material with every other
   * placement in its (definition member, side) bucket (`_buildBatch`); it
   * gets the SAME instant slot-degeneration treatment `_applyHidden` already
   * gives it (the `_refreshSlots` sweep below), since animating it would
   * fade its unrelated batch-mates too. Reduced motion
   * (`env.reducedMotion`) and a non-positive `fadeMs` both fall
   * straight through to the plain instant `setHidden` path.
   */
  setHiddenFaded(hiddenObjectIds: bigint[], hiddenInstanceIds: bigint[], fadeMs: number): void {
    if (fadeMs <= 0 || this.env.reducedMotion()) {
      this.setHidden(hiddenObjectIds, hiddenInstanceIds)
      return
    }
    const nextHiddenObjectIds = new Set(hiddenObjectIds)
    const nextHiddenInstanceIds = new Set(hiddenInstanceIds)
    const now = performance.now()

    for (const [id] of this.objectGroups) {
      const wasHidden = this.hiddenObjectIds.has(id)
      const willHide = nextHiddenObjectIds.has(id)
      if (wasHidden !== willHide) this._startFadeTween('object', id, willHide, now, fadeMs)
    }
    for (const [id] of this.instanceGroups) {
      const wasHidden = this.hiddenInstanceIds.has(id)
      const willHide = nextHiddenInstanceIds.has(id)
      if (wasHidden !== willHide) this._startFadeTween('instance', id, willHide, now, fadeMs)
    }

    this.hiddenObjectIds = nextHiddenObjectIds
    this.hiddenInstanceIds = nextHiddenInstanceIds
    // Def drawing + every batch slot: instant, identical to
    // `_applyHidden` (unchanged) — only `objectGroups`/`instanceGroups`
    // above ever get a tween.
    this._writeDefDrawingState()
    for (const id of this.instanceRecords.keys()) {
      this._refreshSlots(id)
    }
    this._resizeSectionWidget()
  }

  /** Arm one fade tween, folding in whatever opacity an EXISTING tween for
   *  the same id had reached (rather than assuming a hard 0/1 start) so a
   *  rapid isolate → show-all → isolate reverses smoothly instead of
   *  jumping. Applies `fromOpacity` synchronously (not just on the NEXT
   *  `tickFades` tick) so an external render triggered before the next
   *  animation frame — synchronous, off the RAF loop — can never catch a
   *  fade-in mid-arm still showing its old, un-tweened opacity. Making an id
   *  visible again (`hiding` false) un-hides its group immediately too — the
   *  tween then animates its opacity UP from `fromOpacity`, rather than
   *  leaving it invisible until the tween completes. */
  private _startFadeTween(kind: 'object' | 'instance', id: bigint, hiding: boolean, now: number, durationMs: number): void {
    const key = `${kind}:${id}`
    const existing = this.fadeTweens.get(key)
    const fromOpacity = existing !== undefined ? this._fadeOpacityAt(existing, now) : hiding ? 1 : 0
    this.fadeTweens.set(key, { kind, id, fromOpacity, toOpacity: hiding ? 0 : 1, startMs: now, durationMs, hideOnComplete: hiding })
    if (kind === 'object') {
      const g = this.objectGroups.get(id)
      if (g !== undefined) {
        if (!hiding) g.group.visible = true
        this._setObjectOpacity(g, fromOpacity)
      }
    } else {
      const g = this.instanceGroups.get(id)
      if (g !== undefined) {
        if (!hiding) g.group.visible = true
        this._setInstanceOpacity(g, fromOpacity)
      }
    }
  }

  private _fadeOpacityAt(t: FadeTween, now: number): number {
    const elapsed = now - t.startMs
    const p = t.durationMs <= 0 ? 1 : Math.min(1, Math.max(0, elapsed / t.durationMs))
    return t.fromOpacity + (t.toOpacity - t.fromOpacity) * p
  }

  /**
   * Advance every in-flight fade tween by one rendered frame — called from
   * `Viewport.tsx`'s render loop every frame (cheap no-op, a single
   * `Map.size` check, whenever nothing is fading). Returns whether any tween
   * is STILL in flight after this call, so the caller can force a render
   * this frame even when nothing else changed (an opacity-only change
   * doesn't otherwise mark the scene dirty).
   */
  tickFades(now: number): boolean {
    // The per-frame hook: the section-cut profile catches up here too.
    this._flushSectionCut()
    if (this.fadeTweens.size === 0) return false
    for (const [key, t] of this.fadeTweens) {
      const opacity = this._fadeOpacityAt(t, now)
      if (t.kind === 'object') {
        const g = this.objectGroups.get(t.id)
        if (g !== undefined) this._setObjectOpacity(g, opacity)
      } else {
        const g = this.instanceGroups.get(t.id)
        if (g !== undefined) this._setInstanceOpacity(g, opacity)
      }
      if (now - t.startMs >= t.durationMs) {
        this.fadeTweens.delete(key)
        if (t.hideOnComplete) {
          // The solid is gone now; its profile goes with it next frame.
          this._markSectionCutDirty()
          if (t.kind === 'object') {
            const g = this.objectGroups.get(t.id)
            if (g !== undefined) {
              g.group.visible = false
              this._setObjectOpacity(g, 1)
            }
          } else {
            const g = this.instanceGroups.get(t.id)
            if (g !== undefined) {
              g.group.visible = false
              this._setInstanceOpacity(g, 1)
            }
          }
        }
      }
    }
    return this.fadeTweens.size > 0
  }

  /** Whether a world object draws: not hidden, or hidden only as isolation's
   *  faded context. */
  private _objectDrawn(id: bigint): boolean {
    return !this.hiddenObjectIds.has(id) || (this.isolationFade?.objects.has(id) ?? false)
  }

  /** Whether an instance's group draws (see `_objectDrawn`). */
  private _instanceDrawn(id: bigint): boolean {
    return !this.hiddenInstanceIds.has(id) || (this.isolationFade?.instances.has(id) ?? false)
  }

  /** Opacity factor isolation puts on one placed member of one instance. */
  private _isolationMemberFactor(instanceId: bigint, memberId: bigint): number {
    const shown = this.isolationFade?.instances.get(instanceId)
    if (shown === undefined) return 1
    return shown.has(memberId) ? 1 : ISOLATION_FADE_OPACITY
  }

  /** Re-apply visibility for all objects, instances, and definition-owned
   * drawing. Batched instances hide by degenerating their slot
   * matrices (no materialization needed); materialized ones use
   * group.visible. The drawing inside a definition rides its instance's own
   * hidden state (delta-review finding: hiding an instance left it rendering
   * at full strength — the fat-line/region-fill geometry hides with the
   * solids it's drawn on top of). */
  private _applyHidden(): void {
    this._syncPlacementsShown()
    for (const [id, g] of this.objectGroups) {
      g.group.visible = this._objectDrawn(id)
    }
    this.worldBatches.touchAll()
    for (const [id, g] of this.instanceGroups) {
      g.group.visible = this._instanceDrawn(id)
    }
    this._writeDefDrawingState()
    for (const id of this.instanceRecords.keys()) {
      this._refreshSlots(id)
    }
  }

  /** Which of an instance's `count` expanded placements its definition
   * shows (see `Placement.shown`); all of them when the kernel's answer
   * does not line up with the expansion. */
  private _placementsShown(instanceId: bigint, count: number): boolean[] {
    const flags = this.wasmScene.instance_expanded_shown(instanceId)
    return Array.from({ length: count }, (_, i) => flags.length !== count || flags[i] !== 0)
  }

  /** Re-read every placement's `shown` flag (a member's hidden flag or its
   * tag's visibility changed) into the records and the materialized
   * groups; the caller rewrites the batch slots. */
  private _syncPlacementsShown(): void {
    for (const [id, rec] of this.instanceRecords) {
      const shown = this._placementsShown(id, rec.placements.length)
      rec.placements.forEach((p, i) => {
        p.shown = shown[i]
      })
      const g = this.instanceGroups.get(id)
      if (g === undefined) continue
      g.facesMeshes.forEach((m, i) => {
        m.visible = shown[i]
      })
      g.edgesLines.forEach((l, i) => {
        l.visible = shown[i]
        const t = g.tangentLines[i]
        if (t !== null) t.visible = shown[i] && this.tangentEdgesVisible
      })
    }
  }

  // ------------------------------------------------------------ print pass
  //
  // A print (docs/design/printing.md §7) renders the LIVE scene with a
  // print camera into an offscreen target, after temporarily reshaping it:
  // native 1-px `GL_LINES` edges are hidden and replaced by a fat-line
  // overlay with a physical weight (built by the caller from
  // `collectPrintEdgeSegments`), highlight overlays go away, "Line art"
  // swaps every face material for flat white, and a Selection extent hides
  // everything that isn't selected. `beginPrintPass`/`endPrintPass` bracket
  // that; every mutation is recorded and undone in reverse, so the on-screen
  // scene is byte-identical afterwards.

  private printPassUndo: (() => void)[] | null = null

  /** Selected object/instance ids as the renderer knows them (for the print
   * dialog's Selection extent). */
  getSelectedIds(): { objects: bigint[]; instances: bigint[] } {
    return { objects: [...this.selectedObjectIds], instances: [...this.selectedInstanceIds] }
  }

  beginPrintPass(opts: PrintPassOptions): void {
    // A pass already open belongs to a render in flight (they yield between
    // pages); a second begin would silently reshape it. Fail loudly instead
    // — the print pipeline serializes passes, so this is a bug, not a state.
    if (this.printPassUndo !== null) throw new Error('SceneRenderer: a print pass is already active')
    const undo: (() => void)[] = []
    const hideObj = (o: THREE.Object3D | null): void => {
      if (o === null) return
      const was = o.visible
      o.visible = false
      undo.push(() => {
        o.visible = was
      })
    }

    // Isolation and Hide Rest of Model are view aids, never part of a print:
    // the pass shows the document as the person hid it (no faded context,
    // nothing either of them hid).
    if (this.isolationFade !== null || this.restBaseHidden !== null) {
      const savedFade = this.isolationFade
      const savedBase = this.isolationBaseHidden
      const savedObjects = this.hiddenObjectIds
      const savedInstances = this.hiddenInstanceIds
      this.isolationFade = null
      this.isolationBaseHidden = null
      const base = savedBase ?? this.restBaseHidden
      this.hiddenObjectIds = new Set(base?.objects ?? [])
      this.hiddenInstanceIds = new Set(base?.instances ?? [])
      this._applyIsolation()
      this._applyHidden()
      undo.push(() => {
        this.isolationFade = savedFade
        this.isolationBaseHidden = savedBase
        this.hiddenObjectIds = savedObjects
        this.hiddenInstanceIds = savedInstances
        this._applyIsolation()
        this._applyHidden()
      })
    }

    // A Scene's hidden sets replace the live ones for the pass; a Selection
    // extent then hides every object/instance outside the set — both through
    // the same hidden-set machinery a real hide uses (batch slots included).
    if (opts.restrictTo !== null || (opts.hiddenOverride !== undefined && opts.hiddenOverride !== null)) {
      const savedObjects = this.hiddenObjectIds
      const savedInstances = this.hiddenInstanceIds
      const baseO = opts.hiddenOverride ? new Set(opts.hiddenOverride.objects) : savedObjects
      const baseI = opts.hiddenOverride ? new Set(opts.hiddenOverride.instances) : savedInstances
      const ho = new Set(baseO)
      const hi = new Set(baseI)
      if (opts.restrictTo !== null) {
        for (const id of this.objectGroups.keys()) if (!opts.restrictTo.objects.has(id)) ho.add(id)
        for (const id of this.instanceRecords.keys()) if (!opts.restrictTo.instances.has(id)) hi.add(id)
      }
      this.hiddenObjectIds = ho
      this.hiddenInstanceIds = hi
      this._applyHidden()
      undo.push(() => {
        this.hiddenObjectIds = savedObjects
        this.hiddenInstanceIds = savedInstances
        this._applyHidden()
      })
      if (opts.restrictTo !== null) hideObj(this.sketchGroup)
    }

    // Native edges (replaced by the caller's fat overlay) and every
    // selection/hover overlay.
    for (const g of this.objectGroups.values()) {
      hideObj(g.edgesLines)
      hideObj(g.tangentLines)
    }
    for (const g of this.instanceGroups.values()) {
      for (const e of g.edgesLines) hideObj(e)
      for (const t of g.tangentLines) hideObj(t)
    }
    for (const b of this.batches.values()) {
      hideObj(b.edges)
      hideObj(b.tangent)
    }
    hideObj(this.guideHighlight)
    hideObj(this.annotationHighlight)
    hideObj(this.sketchHighlight)
    hideObj(this.imprintHighlight)
    hideObj(this.hoverGroup)
    for (const line of this.healthRimLines) hideObj(line)
    for (const line of this.healthFocusLines) hideObj(line)
    for (const cloud of this.healthPointClouds) hideObj(cloud)
    if (!opts.includeGuides) hideObj(this.guidesGroup)

    if (opts.sketchLineWidthPx !== undefined) {
      const px = opts.sketchLineWidthPx
      const setMaterialWidth = (mat: LineMaterial): void => {
        const was = mat.linewidth
        const wasAbs = mat.userData.absoluteWidth
        mat.linewidth = px
        // Keep `setFatLineWidthScale` off it for the duration.
        mat.userData.absoluteWidth = true
        undo.push(() => {
          mat.linewidth = was
          if (wasAbs === undefined) delete mat.userData.absoluteWidth
          else mat.userData.absoluteWidth = wasAbs
        })
      }
      for (const line of [this.sketchLines, this.sketchLinesAttached, this.sketchLinesPlain]) {
        if (line !== null) setMaterialWidth(line.material as LineMaterial)
      }
      for (const mat of this._defLineMaterials()) setMaterialWidth(mat)
    }

    if (opts.style === 'lineart') {
      const cache = new Map<string, THREE.MeshBasicMaterial>()
      const whiteFor = (src: THREE.Material): THREE.MeshBasicMaterial => {
        const clip = src.clippingPlanes ?? null
        const key = `${src.side}|${clip !== null && clip.length > 0 ? 'clip' : 'noclip'}`
        let m = cache.get(key)
        if (m === undefined) {
          m = new THREE.MeshBasicMaterial({
            color: 0xffffff,
            side: src.side,
            polygonOffset: true,
            polygonOffsetFactor: DEPTH_BIAS.FACE,
            polygonOffsetUnits: DEPTH_BIAS.FACE,
            clippingPlanes: clip !== null && clip.length > 0 ? clip : null,
          })
          // Honor the live render mode on paper (what you see is what prints).
          m.userData.baseOpacity = 1
          this._applyFaceMat(m, 1)
          cache.set(key, m)
        }
        return m
      }
      const swap = (mesh: THREE.Mesh): void => {
        const orig = mesh.material
        const first = Array.isArray(orig) ? orig[0] : orig
        if (first === undefined) return
        mesh.material = whiteFor(first)
        undo.push(() => {
          mesh.material = orig
        })
      }
      for (const g of this.objectGroups.values()) swap(g.facesMesh)
      for (const g of this.instanceGroups.values()) for (const m of g.facesMeshes) swap(m)
      for (const b of this.batches.values()) swap(b.mesh)
      // Sketch fills off, sketch lines to ink.
      for (const m of this.sketchRegionMeshes.values()) hideObj(m)
      for (const m of this._defFillMeshes()) hideObj(m)
      const inkMaterial = (mat: LineMaterial): void => {
        const was = mat.color.getHex()
        mat.color.setHex(0x000000)
        undo.push(() => {
          mat.color.setHex(was)
        })
      }
      for (const line of [this.sketchLines, this.sketchLinesAttached, this.sketchLinesPlain]) {
        if (line !== null) inkMaterial(line.material as LineMaterial)
      }
      for (const mat of this._defLineMaterials()) inkMaterial(mat)
      undo.push(() => {
        for (const m of cache.values()) m.dispose()
      })
    }

    this.printPassUndo = undo
    this.worldBatches.touchAll()
  }

  endPrintPass(): void {
    const undo = this.printPassUndo
    if (undo === null) return
    this.printPassUndo = null
    for (let i = undo.length - 1; i >= 0; i--) undo[i]()
    this.worldBatches.touchAll()
    const refresh = this.refreshAfterPrint
    const sync = this.syncAfterPrint
    this.refreshAfterPrint = false
    this.syncAfterPrint = false
    // A rebuild reads the palette and the strength afresh. Otherwise the
    // materials just restored missed any strength set during a line-art pass.
    if (refresh) this.refresh()
    else {
      this._applyReflectionStrength()
      if (sync) this.syncPaletteOpacity()
    }
  }

  /**
   * World-space `[ax,ay,az,bx,by,bz,…]` for every VISIBLE object/instance
   * edge (respecting hidden sets, batch slot suppression, and an active
   * `beginPrintPass` restriction) — the input for a print pass's fat-line
   * edge overlay (`makeFatSegments` takes exactly this layout).
   */
  collectPrintEdgeSegments(): Float32Array {
    this.scene.updateMatrixWorld(true)
    const chunks: Float32Array[] = []
    let total = 0
    const v = new THREE.Vector3()
    const pushTransformed = (src: ArrayLike<number>, m: THREE.Matrix4): void => {
      const out = new Float32Array(src.length)
      for (let i = 0; i + 2 < src.length; i += 3) {
        v.set(src[i], src[i + 1], src[i + 2]).applyMatrix4(m)
        out[i] = v.x
        out[i + 1] = v.y
        out[i + 2] = v.z
      }
      chunks.push(out)
      total += out.length
    }
    const positionsOf = (obj: THREE.Object3D & { geometry: THREE.BufferGeometry }): ArrayLike<number> | null => {
      const attr = obj.geometry.getAttribute('position') as THREE.BufferAttribute | undefined
      return attr === undefined ? null : (attr.array as ArrayLike<number>)
    }
    for (const g of this.objectGroups.values()) {
      if (!g.group.visible) continue
      const pos = positionsOf(g.edgesLines)
      if (pos !== null) pushTransformed(pos, g.edgesLines.matrixWorld)
      if (this.tangentEdgesVisible && g.tangentLines !== null) {
        const tpos = positionsOf(g.tangentLines)
        if (tpos !== null) pushTransformed(tpos, g.tangentLines.matrixWorld)
      }
    }
    for (const g of this.instanceGroups.values()) {
      if (!g.group.visible) continue
      for (const [i, e] of g.edgesLines.entries()) {
        // A member its definition hides (the print pass hides every edge
        // line, so the face mesh tells).
        if (g.facesMeshes[i]?.visible === false) continue
        const pos = positionsOf(e)
        if (pos !== null) pushTransformed(pos, e.matrixWorld)
        const t = g.tangentLines[i]
        if (this.tangentEdgesVisible && t !== null) {
          const tpos = positionsOf(t)
          if (tpos !== null) pushTransformed(tpos, t.matrixWorld)
        }
      }
    }
    const slotMatrix = new THREE.Matrix4()
    for (const b of this.batches.values()) {
      const pos = positionsOf(b.edges)
      if (pos === null) continue
      const tpos = this.tangentEdgesVisible && b.tangent !== null ? positionsOf(b.tangent) : null
      const count = b.mesh.count
      for (let slot = 0; slot < count; slot++) {
        if (b.suppressedSlots.has(slot)) continue
        b.mesh.getMatrixAt(slot, slotMatrix)
        pushTransformed(pos, slotMatrix)
        if (tpos !== null) pushTransformed(tpos, slotMatrix)
      }
    }
    const out = new Float32Array(total)
    let off = 0
    for (const c of chunks) {
      out.set(c, off)
      off += c.length
    }
    return out
  }

  /**
   * The annotations as plain world-space line work + labels, for a vector
   * (line-art) print or SVG export (docs/design/printing.md §7b): every
   * live annotation's fixed segments plus its raw dimension line, and its
   * label at the base text anchor. Camera-independent by design (no gap
   * layout — the vector page draws labels with a paper halo instead).
   */
  collectAnnotationDrawing(): AnnotationDrawing {
    const segments: number[] = []
    const arrows: AnnotationDrawing['arrows'] = []
    const labels: AnnotationDrawing['labels'] = []
    if (!this.annotationsGroup.visible) return { segments, labels, arrows }
    for (const info of this.annotationBase.values()) {
      segments.push(...info.fixed)
      if (info.dimLine !== null) {
        segments.push(...info.dimLine.a, ...info.dimLine.b)
      }
      for (const o of info.marks.overshoots) {
        segments.push(...o.from, o.from[0] + o.dir[0] * o.maxLen, o.from[1] + o.dir[1] * o.maxLen, o.from[2] + o.dir[2] * o.maxLen)
      }
      for (const t of info.marks.ticks) pushCenterTick(segments, t.center, t.normal, t.maxHalf)
      for (const a of info.arrows) arrows.push({ tip: [...a.tip], dir: [...a.dir], maxLen: a.maxLen })
      if (info.label.trim() !== '') {
        const label: AnnotationDrawing['labels'][number] = {
          position: [info.textAnchor[0], info.textAnchor[1], info.textAnchor[2]],
          text: info.label,
          detached: info.detached,
        }
        // A radial label sits past its leader end on screen; the page does
        // the same in paper space, along this direction.
        if (info.orient !== null && info.dimLine === null) label.pushDir = [...info.orient.alignDir]
        labels.push(label)
      }
    }
    return { segments, labels, arrows }
  }

  /** The renderer's current hidden leaf ids (the app's union of eye-hidden
   * and tag-hidden), for callers that need to hand them to the kernel side. */
  getHiddenIds(): { objects: bigint[]; instances: bigint[] } {
    return { objects: [...this.hiddenObjectIds], instances: [...this.hiddenInstanceIds] }
  }

  /** World-space guide line segments and point-marker segments (may be
   * empty) for a print pass that includes guides. */
  collectGuideSegments(): { lines: Float32Array; markers: Float32Array; solid: Float32Array } {
    const grab = (obj: THREE.LineSegments | null): Float32Array => {
      if (obj === null) return new Float32Array(0)
      const attr = obj.geometry.getAttribute('position') as THREE.BufferAttribute | undefined
      if (attr === undefined) return new Float32Array(0)
      const src = attr.array as ArrayLike<number>
      const out = new Float32Array(src.length)
      const v = new THREE.Vector3()
      obj.updateWorldMatrix(true, false)
      for (let i = 0; i + 2 < src.length; i += 3) {
        v.set(src[i], src[i + 1], src[i + 2]).applyMatrix4(obj.matrixWorld)
        out[i] = v.x
        out[i + 1] = v.y
        out[i + 2] = v.z
      }
      return out
    }
    // Lines are rebuilt at a fixed long reach, not copied from the live
    // window: a page is rendered from its own camera and zoom.
    // A fat line carries one dash pattern, so a print draws a guide either
    // dashed or, when its stipple is solid (0xFFFF), unbroken.
    const dashed: number[] = []
    const solid: number[] = []
    this.guideDefs.forEach(({ o, d, lo, hi, stipple }) => {
      const h = GUIDE_PRINT_HALF_LENGTH
      const [s0, s1] = stretchToUse(-h, h, lo, hi) ?? [0, 0]
      ;(stipple === 0xffff ? solid : dashed).push(o[0] + d[0] * s0, o[1] + d[1] * s0, o[2] + d[2] * s0, o[0] + d[0] * s1, o[1] + d[1] * s1, o[2] + d[2] * s1)
    })
    return { lines: new Float32Array(dashed), markers: grab(this.guideMarkers), solid: new Float32Array(solid) }
  }

  /**
   * Visit the world-space bounding box of every visible piece of model
   * geometry — each object, each materialized instance placement, each live
   * batch slot — plus (optionally) the sketch and annotation groups. The
   * print layout projects these onto the view plane to size a scaled print
   * (docs/design/printing.md §7 "Extent math"); per-object boxes keep an
   * oblique view's extent tight where one whole-scene AABB would not.
   */
  forEachVisibleWorldBox(cb: (box: THREE.Box3) => void, opts: { includeSketches: boolean; includeAnnotations: boolean }): void {
    this.scene.updateMatrixWorld(true)
    const box = new THREE.Box3()
    const localBox = (geo: THREE.BufferGeometry): THREE.Box3 | null => {
      if (geo.boundingBox === null) geo.computeBoundingBox()
      return geo.boundingBox
    }
    for (const g of this.objectGroups.values()) {
      if (!g.group.visible) continue
      const bb = localBox(g.facesMesh.geometry)
      if (bb === null || bb.isEmpty()) continue
      cb(box.copy(bb).applyMatrix4(g.facesMesh.matrixWorld))
    }
    for (const g of this.instanceGroups.values()) {
      if (!g.group.visible) continue
      for (const m of g.facesMeshes) {
        if (!m.visible) continue // a member its definition hides
        const bb = localBox(m.geometry)
        if (bb === null || bb.isEmpty()) continue
        cb(box.copy(bb).applyMatrix4(m.matrixWorld))
      }
    }
    const slotMatrix = new THREE.Matrix4()
    for (const b of this.batches.values()) {
      const bb = localBox(b.mesh.geometry)
      if (bb === null || bb.isEmpty()) continue
      for (let slot = 0; slot < b.mesh.count; slot++) {
        if (b.suppressedSlots.has(slot)) continue
        b.mesh.getMatrixAt(slot, slotMatrix)
        cb(box.copy(bb).applyMatrix4(slotMatrix))
      }
    }
    if (opts.includeSketches && this.sketchGroup.visible) {
      box.setFromObject(this.sketchGroup)
      if (!box.isEmpty()) cb(box)
    }
    if (opts.includeAnnotations && this.annotationsGroup.visible) {
      box.setFromObject(this.annotationsGroup)
      if (!box.isEmpty()) cb(box)
    }
  }

  /**
   * Visit the world-space position of every vertex of visible model
   * geometry (the same set `forEachVisibleWorldBox` covers, plus the sketch
   * and annotation groups' own vertices when asked) — the exact silhouette
   * a fit needs, where a bounding box over-estimates any oblique view. A
   * whole-scene point budget (`maxPoints`, default 2 M) bounds the visit; a
   * mesh past it contributes its box corners (never fewer points than the
   * truth needs).
   */
  forEachVisibleWorldPoint(cb: (p: THREE.Vector3) => void, opts: { includeSketches: boolean; includeAnnotations: boolean; maxPoints?: number }): void {
    this.scene.updateMatrixWorld(true)
    // Exact vertices while the whole-scene budget lasts (a fit or an extent
    // is a framing decision: exact where affordable); a mesh that would
    // overrun it contributes its bounding-box corners instead — an
    // over-estimate, never an under-estimate. Skipping vertices would risk
    // dropping the very extreme one.
    let remaining = opts.maxPoints ?? 2_000_000
    const v = new THREE.Vector3()
    const emit = (geo: THREE.BufferGeometry, m: THREE.Matrix4): void => {
      const pos = geo.getAttribute('position')
      if (pos === undefined) return
      const n = pos.count
      if (n <= remaining) {
        remaining -= n
        for (let i = 0; i < n; i++) {
          v.fromBufferAttribute(pos, i).applyMatrix4(m)
          cb(v)
        }
        return
      }
      if (geo.boundingBox === null) geo.computeBoundingBox()
      const bb = geo.boundingBox
      if (bb === null || bb.isEmpty()) return
      for (let i = 0; i < 8; i++) {
        v.set(i & 1 ? bb.max.x : bb.min.x, i & 2 ? bb.max.y : bb.min.y, i & 4 ? bb.max.z : bb.min.z).applyMatrix4(m)
        cb(v)
      }
    }
    for (const g of this.objectGroups.values()) {
      if (!g.group.visible) continue
      emit(g.facesMesh.geometry, g.facesMesh.matrixWorld)
    }
    for (const g of this.instanceGroups.values()) {
      if (!g.group.visible) continue
      for (const m of g.facesMeshes) if (m.visible) emit(m.geometry, m.matrixWorld)
    }
    const slotMatrix = new THREE.Matrix4()
    for (const b of this.batches.values()) {
      for (let slot = 0; slot < b.mesh.count; slot++) {
        if (b.suppressedSlots.has(slot)) continue
        b.mesh.getMatrixAt(slot, slotMatrix)
        emit(b.mesh.geometry, slotMatrix)
      }
    }
    // Sketches and annotations are fat lines and billboards whose 'position'
    // attributes are not world vertices (instanced quads); their boxes are
    // exact enough — visit the box corners.
    const box = new THREE.Box3()
    const corners = (): void => {
      for (let i = 0; i < 8; i++) {
        v.set(i & 1 ? box.max.x : box.min.x, i & 2 ? box.max.y : box.min.y, i & 4 ? box.max.z : box.min.z)
        cb(v)
      }
    }
    if (opts.includeSketches && this.sketchGroup.visible) {
      box.setFromObject(this.sketchGroup)
      if (!box.isEmpty()) corners()
    }
    if (opts.includeAnnotations && this.annotationsGroup.visible) {
      box.setFromObject(this.annotationsGroup)
      if (!box.isEmpty()) corners()
    }
  }

  /**
   * Put every face mesh (objects, instances, batches) on `layer` (or take
   * it off) — the print pass renders a faces-only normal/depth pass through
   * a camera restricted to that layer to find silhouettes for Line art.
   */
  setFacesLayer(layer: number, on: boolean): void {
    const set = (o: THREE.Object3D): void => {
      if (on) o.layers.enable(layer)
      else o.layers.disable(layer)
    }
    for (const g of this.objectGroups.values()) set(g.facesMesh)
    this.worldBatches.setFacesLayer(layer, on)
    for (const g of this.instanceGroups.values()) for (const m of g.facesMeshes) set(m)
    for (const b of this.batches.values()) set(b.mesh)
  }

  /** Every solid face mesh the renderer draws — object faces, materialized
   * instance faces, instanced batches (never edges, sketch, or guides). The
   * set `setFacesLayer` walks; read by the drawn-visibility pick rule
   * (`drawnVisibility.ts`). */
  faceMeshes(): THREE.Object3D[] {
    const out: THREE.Object3D[] = []
    for (const g of this.objectGroups.values()) out.push(g.facesMesh)
    for (const g of this.instanceGroups.values()) for (const m of g.facesMeshes) out.push(m)
    for (const b of this.batches.values()) out.push(b.mesh)
    return out
  }

  /** The face meshes that draw one kernel face owner: the world object's mesh,
   * or, for a definition member picked through `instance`, that instance's
   * materialized per-placement meshes plus every batch holding one of its
   * slots. Null when none can be resolved (the caller must then not assume
   * anything about how the owner is drawn). */
  faceMeshesForOwner(object: bigint, instance: bigint | undefined): THREE.Object3D[] | null {
    if (instance === undefined) {
      const g = this.objectGroups.get(object)
      return g === undefined ? null : [g.facesMesh]
    }
    const out: THREE.Object3D[] = []
    const g = this.instanceGroups.get(instance)
    if (g !== undefined) g.memberIds.forEach((m, i) => { if (m === object) out.push(g.facesMeshes[i]) })
    for (const b of this.batches.values()) {
      if (b.memberId === object && b.slotOf.has(instance)) out.push(b.mesh)
    }
    return out.length === 0 ? null : out
  }

  /** The active section clip plane(s) as the face materials carry them —
   * for an override material that must cut the same way. */
  getSectionClipPlanes(): THREE.Plane[] {
    return this.sectionClipPlane === null ? [] : [this.sectionClipPlane]
  }

  /** Apply the context fade to all objects, instances, and sketches. */
  /** True when there is any solid geometry (objects or instances) to export. */
  hasExportableGeometry(): boolean {
    return this.objectGroups.size > 0 || this.instanceRecords.size > 0
  }

  /**
   * Build a throwaway THREE scene graph holding only the solid geometry —
   * object + instance *face* meshes, never edges, sketch, or guides — for
   * handing to a glTF exporter.
   *
   * Face materials are rebuilt as clean `MeshStandardMaterial` (metalness 0 /
   * roughness 1) carrying the true base color / texture / per-vertex colors,
   * with opacity reset to each material's real alpha (`userData.baseOpacity`)
   * so transient isolation dimming never leaks into the export. Selection
   * highlight only recolors edges (excluded here), so it cannot leak either.
   * Geometry buffers and textures are *shared by reference* with the live scene
   * (the exporter only reads them); the returned materials are fresh and must
   * be released by the caller via `disposeExportScene`.
   *
   * Instance nodes carry their pose as a node transform, so the exporter emits
   * real glTF node hierarchy + per-instance transforms.
   */
  buildExportScene(): THREE.Group {
    const root = new THREE.Group()
    root.name = 'HewModel'
    // Hew's world (and this three.js scene — camera.up = +Z) is Z-up, but glTF
    // is defined Y-up. Rotate the export root −90° about X so the emitted file is
    // a spec-compliant Y-up document (correct in Blender and round-tripping
    // through our own Y-up importer, which applies the inverse y_up_to_z_up).
    root.matrixAutoUpdate = false
    root.matrix.makeRotationX(-Math.PI / 2)
    root.matrixWorldNeedsUpdate = true

    const toStandard = (m: FaceMaterial): THREE.MeshStandardMaterial => {
      const baseOpacity = (m.userData.baseOpacity as number | undefined) ?? 1
      return new THREE.MeshStandardMaterial({
        color: m.color.clone(),
        map: m.map ?? null,
        vertexColors: m.vertexColors,
        side: m.side,
        metalness: 0,
        roughness: 1,
        transparent: baseOpacity < 1,
        opacity: baseOpacity,
      })
    }

    const exportMesh = (src: THREE.Mesh, name: string): THREE.Mesh => {
      const mat = src.material
      const newMat = Array.isArray(mat)
        ? mat.map((m) => toStandard(m as FaceMaterial))
        : toStandard(mat as FaceMaterial)
      const out = new THREE.Mesh(src.geometry, newMat)
      out.name = name
      return out
    }

    // Document ids ride along as userData strings (never bigint — exporters
    // like GLTFExporter JSON-serialize userData into extras), so structured
    // exporters (3MF) can look up display names without parsing node names.
    for (const [id, g] of this.objectGroups) {
      const mesh = exportMesh(g.facesMesh, `Object_${id}`)
      mesh.userData.hewObjectId = id.toString()
      root.add(mesh)
    }

    // Node-per-instance with geometry shared by reference — the batch exists
    // for every rendered placement (materializing only zeroes its slot), so
    // its geometry + materials are the export source for batched AND
    // materialized instances alike.
    for (const [id, rec] of this.instanceRecords) {
      const node = new THREE.Group()
      node.name = `Instance_${id}`
      node.userData.hewInstanceId = id.toString()
      node.matrixAutoUpdate = false
      node.matrix.copy(rec.matrix)
      node.matrixWorldNeedsUpdate = true
      // One child per PLACEMENT (a nested definition can place the same
      // member more than once) — its own transform is the placement's
      // def-local pose; this node already carries the instance's own pose.
      rec.placements.forEach((placement, pi) => {
        const memberId = placement.memberId
        const key = this._batchKeyFor(memberId, placement)
        const batch = key !== undefined ? this.batches.get(key) : undefined
        if (batch === undefined) return
        const mesh = exportMesh(batch.mesh, `Instance_${id}_member_${memberId}_${pi}`)
        mesh.userData.hewObjectId = memberId.toString()
        mesh.matrixAutoUpdate = false
        mesh.matrix.copy(placement.localMatrix)
        mesh.matrixWorldNeedsUpdate = true
        node.add(mesh)
      })
      root.add(node)
    }

    return root
  }

  /**
   * Release the fresh materials created by `buildExportScene`. Geometry and
   * textures are shared with the live scene and are intentionally left intact.
   */
  disposeExportScene(root: THREE.Group): void {
    root.traverse((obj) => {
      const mesh = obj as THREE.Mesh
      if (mesh.isMesh !== true) return
      const mat = mesh.material
      if (Array.isArray(mat)) {
        for (const m of mat) m.dispose()
      } else {
        mat.dispose()
      }
    })
  }

  /**
   * Re-read per-material alpha from the palette and apply it to every built
   * face material in place — object groups, member batches, and materialized
   * instances alike.
   *
   * Palette alpha is live render state, never baked into tessellated
   * geometry (see the kernel's `set_material_alpha`), so this is the entire
   * refresh an opacity edit — or its undo/redo, whose `DocChange` is
   * deliberately empty — needs: no re-tessellation, no wasm mesh pull, no
   * GPU buffer re-upload. Effective opacities (base × isolation dim) are
   * reasserted by re-running `_applyIsolation`, the same path that already
   * owns the transparent/depthWrite flags.
   *
   * The one exception: when a material now calls for the other face shader
   * (it gained or lost its physically based properties in realistic mode),
   * this rebuilds through `refresh()` instead. During a print pass the whole
   * sync waits for `endPrintPass` (a line-art pass has the real materials
   * swapped out, so nothing here would reach them).
   */
  syncPaletteOpacity(): boolean {
    if (this.printPassUndo !== null) {
      this.syncAfterPrint = true
      return false
    }
    const infoCache = new Map<string, ViewerMaterialJs | undefined>()
    const infoOf = (midStr: string): ViewerMaterialJs | undefined => {
      if (!infoCache.has(midStr)) infoCache.set(midStr, this.wasmScene.material_info(BigInt(midStr)))
      return infoCache.get(midStr)
    }
    let kindChanged = false
    const checkKind = (mat: THREE.Material | THREE.Material[]) => {
      for (const m of Array.isArray(mat) ? mat : [mat]) {
        const midStr = m.userData.materialId as string | undefined
        if (midStr === undefined || kindChanged) continue
        // Against what would be built now, not the palette alone: with the
        // mode off or no environment, every material is built Phong.
        const kind: FaceKind = this._reflectionFor(infoOf(midStr)) === null ? 'phong' : 'standard'
        kindChanged = kind !== m.userData.kind
      }
    }
    const touch = (mat: THREE.Material | THREE.Material[]) => {
      for (const m of Array.isArray(mat) ? mat : [mat]) {
        const midStr = m.userData.materialId as string | undefined
        if (midStr === undefined) continue
        const info = infoOf(midStr)
        m.userData.baseOpacity = info !== undefined ? info.a() / 255 : 1
        // The surface factors are palette state too (`set_material_pbr`).
        if (info !== undefined) {
          this._applyPbrLook(m as FaceMaterial, midStr, info, (m as FaceMaterial).map !== null)
        }
      }
    }
    const forEachFaceMaterial = (fn: (mat: THREE.Material | THREE.Material[]) => void) => {
      for (const g of this.objectGroups.values()) fn(g.facesMesh.material)
      for (const b of this.batches.values()) fn(b.mesh.material)
      for (const g of this.instanceGroups.values()) {
        for (const mesh of g.facesMeshes) fn(mesh.material)
      }
    }
    forEachFaceMaterial(checkKind)
    if (!kindChanged) forEachFaceMaterial(touch)
    for (const info of infoCache.values()) info?.free?.()
    if (kindChanged) this.refresh()
    else this._applyIsolation()
    return kindChanged
  }

  // ── Section plane (DESIGN §3/§4) ─────────────────────────────────────────
  //
  // A section clip is applied as `material.clippingPlanes` on SOLID face AND
  // edge materials — object groups, instanced batches, and materialized
  // instances — and on committed drafting (sketch lines and region fills,
  // world and definition-held), which SketchUp's section planes cut too
  // (`_forEachSolidMaterial`). Overlays (grid, axes, cues, selection
  // highlights, gizmos, guides, annotations and the section widget itself)
  // live in groups `_forEachSolidMaterial` never visits, so they are
  // excluded from clipping BY CONSTRUCTION rather than by an opt-out flag —
  // there is no global `renderer.clippingPlanes` anywhere in this file.
  // `renderer.localClippingEnabled = true` is the Viewport's one-line
  // responsibility (it owns the THREE.WebGLRenderer); this class only ever
  // touches per-material `clippingPlanes`.

  /**
   * Every material considered "solid" for section-plane purposes: object,
   * batch, and materialized-instance FACE and EDGE materials, plus the
   * committed drafting lines and region fills (world and per instance).
   * Edges are included so a cut edge doesn't visually float past the
   * clipped face it used to outline; drafting so a plan cut through a
   * building does not show every floor's lines at once (SketchUp cuts
   * them as well). Overlay/cue/gizmo/guide/annotation materials are never
   * visited here, which is what keeps them un-clippable.
   */
  private _forEachSolidMaterial(fn: (m: THREE.Material) => void): void {
    const touch = (mat: THREE.Material | THREE.Material[]) => {
      for (const m of Array.isArray(mat) ? mat : [mat]) fn(m)
    }
    if (this.sketchLines !== null) touch(this.sketchLines.material)
    if (this.sketchLinesAttached !== null) touch(this.sketchLinesAttached.material)
    if (this.sketchLinesPlain !== null) touch(this.sketchLinesPlain.material)
    for (const mesh of this.sketchRegionMeshes.values()) touch(mesh.material)
    for (const m of this._defLineMaterials()) fn(m)
    for (const mesh of this._defFillMeshes()) fn(mesh.material)
    for (const g of this.objectGroups.values()) {
      touch(g.facesMesh.material)
      touch(g.edgesLines.material)
      if (g.tangentLines !== null) touch(g.tangentLines.material)
    }
    for (const b of this.batches.values()) {
      touch(b.mesh.material)
      touch(b.edges.material)
      if (b.tangent !== null) touch(b.tangent.material)
    }
    for (const g of this.instanceGroups.values()) {
      for (const mesh of g.facesMeshes) touch(mesh.material)
      for (const lines of g.edgesLines) touch(lines.material)
      for (const lines of g.tangentLines) if (lines !== null) touch(lines.material)
    }
  }

  /**
   * Apply the CURRENT `sectionClipPlane` state to every currently-rendered
   * solid material: `clippingPlanes = [plane]` + forced `DoubleSide` (so
   * interior walls read at the cut, DESIGN §3) while a plane is set, or
   * `clippingPlanes = null` + each material's own `naturalSide` restored
   * when it is not. Called once per state change (`setSectionPlane`) and
   * again after any geometry rebuild (`refresh`/`refreshTouched`/
   * `refreshInstances`) so freshly-created materials — which start
   * unclipped — pick up whatever section is currently active, exactly like
   * `_applyIsolation`/`_applyHidden` reassert their own state on rebuild.
   */
  private _reassertSectionClip(): void {
    const plane = this.sectionClipPlane
    const planes = plane !== null ? [plane] : null
    this.worldBatches.touchAll()
    this._forEachSolidMaterial((m) => {
      m.clippingPlanes = planes
      const naturalSide = m.userData.naturalSide as THREE.Side | undefined
      if (naturalSide !== undefined) {
        m.side = plane !== null ? THREE.DoubleSide : naturalSide
      }
    })
    if (this.hoverEdgeMaterial !== null) this.hoverEdgeMaterial.clippingPlanes = planes
  }

  /** Rebuild the cut outlines before the next frame (see `sectionCutDirty`). */
  private _markSectionCutDirty(): void {
    this.sectionCutDirty = true
  }

  /** Rebuild the cut outlines now if anything marked them dirty. */
  private _flushSectionCut(): void {
    if (!this.sectionCutDirty) return
    this.sectionCutDirty = false
    this._rebuildSectionCut()
  }

  /**
   * Draw where the active clip passes through every drawn solid, as heavy
   * lines on the plane (SketchUp's section-cut profile). Looking down into
   * a cut post you otherwise see its inside faces in the same color as the
   * floor it stands on, and it vanishes; the outline is what reads as the
   * cut. Marked for rebuild by a plane change (`setSectionPlane`,
   * `updateSectionPlaneOffset`), a geometry rebuild or hide/reveal (every
   * such path ends in `_resizeSectionWidget`) and a fade's completion
   * (`tickFades`), and rebuilt once per frame (`_flushSectionCut`). Walks
   * the same solids the clip lands on: object groups, materialized
   * instances and batch slots, each through its world matrix. A hidden
   * solid has no profile, nor does isolation's faded context (its ghost
   * should not carry heavy black lines), nor a suppressed batch slot.
   * Drafting, guides and annotations have no cut profile.
   */
  private _rebuildSectionCut(): void {
    this._clearSectionCut()
    const plane = this.sectionClipPlane
    if (plane === null) return
    const out: number[] = []
    this.objectsGroup.updateWorldMatrix(true, true)
    this.instancesGroup.updateWorldMatrix(true, true)
    for (const [id, g] of this.objectGroups) {
      if (this.hiddenObjectIds.has(id) || !g.group.visible || !g.facesMesh.visible) continue
      cutTrianglesInto(out, g.facesMesh.geometry, g.facesMesh.matrixWorld, plane)
    }
    for (const [id, g] of this.instanceGroups) {
      if (this.hiddenInstanceIds.has(id) || !g.group.visible) continue
      for (const mesh of g.facesMeshes) {
        if (mesh.visible) cutTrianglesInto(out, mesh.geometry, mesh.matrixWorld, plane)
      }
    }
    const slot = new THREE.Matrix4()
    const world = new THREE.Matrix4()
    for (const b of this.batches.values()) {
      if (!b.mesh.visible) continue
      for (let i = 0; i < b.mesh.count; i++) {
        if (b.suppressedSlots.has(i)) continue
        b.mesh.getMatrixAt(i, slot)
        world.multiplyMatrices(b.mesh.matrixWorld, slot)
        cutTrianglesInto(out, b.mesh.geometry, world, plane)
      }
    }
    if (out.length === 0) return
    this.sectionCutLines = this.fatLines.makeSegments(new Float32Array(out), {
      color: this.sectionCutColor,
      widthPx: this.sectionCutWidthPx,
      // A face lying in the plane on the kept side is coincident with its
      // neighbors' cut lines; the bias settles that tie for the line.
      depthBias: DEPTH_BIAS.SKETCH_LINE,
    })
    this.sectionCutGroup.add(this.sectionCutLines)
  }

  private _clearSectionCut(): void {
    if (this.sectionCutLines !== null) {
      this.fatLines.disposeSegments(this.sectionCutLines)
      this.sectionCutGroup.remove(this.sectionCutLines)
      this.sectionCutLines = null
    }
  }

  /** The section-cut outline segments, as `[ax, ay, az, bx, by, bz]` rows
   * in world space (empty with no active clip), rebuilt first if a change
   * is pending. Test/E2E only. */
  debugSectionCutSegments(): number[][] {
    this._flushSectionCut()
    if (this.sectionCutLines === null) return []
    const start = this.sectionCutLines.geometry.getAttribute('instanceStart') as THREE.InterleavedBufferAttribute
    const end = this.sectionCutLines.geometry.getAttribute('instanceEnd') as THREE.InterleavedBufferAttribute
    const rows: number[][] = []
    for (let i = 0; i < start.count; i++) {
      rows.push([start.getX(i), start.getY(i), start.getZ(i), end.getX(i), end.getY(i), end.getZ(i)])
    }
    return rows
  }

  /**
   * Set (or clear, with null) the active section. Rebuilds the widget
   * overlay (frame + normal arrow — DESIGN §4) and applies/clears the clip
   * on every solid material. `plane.active === false` still shows the
   * widget (dashed/dimmed) but clips nothing (SketchUp's "Active Cut").
   *
   * This is the FULL path: it (re)creates the clip `THREE.Plane` and walks
   * every solid material via `_reassertSectionClip`. A pure offset sweep —
   * the common case, driven continuously from `SectionPlaneTool`'s
   * widget-drag preview — should use `updateSectionPlaneOffset` instead,
   * which mutates the existing Plane object in place and touches no
   * material at all (DESIGN §3: "update the plane in place on offset ...
   * do not rebuild materials").
   */
  setSectionCutStyle(color: [number, number, number] | null, widthPx: number | null): void {
    const hex = color === null ? SECTION_CUT_COLOR : (color[0] << 16) | (color[1] << 8) | color[2]
    // A stored width is in pixels; keep it where a line still reads as a line.
    const width = widthPx === null ? SECTION_CUT_WIDTH_PX : Math.min(Math.max(widthPx, 1), SECTION_CUT_WIDTH_MAX_PX)
    if (hex === this.sectionCutColor && width === this.sectionCutWidthPx) return
    this.sectionCutColor = hex
    this.sectionCutWidthPx = width
    this._markSectionCutDirty()
  }

  setSectionPlane(plane: SectionPlane | null): void {
    this.currentSectionPlane = plane
    this._rebuildSectionWidget(plane)

    const clipping = plane !== null && plane.active ? plane : null
    if (clipping === null) {
      this.sectionClipPlane = null
    } else {
      // three.js KEEPS the side its clip-plane normal points toward and
      // discards the other. A section must REMOVE the near/outer side you
      // clicked (the side the section's normal — the face's outward normal —
      // points toward) and KEEP the far interior, so lowering a horizontal
      // section removes the TOP and exposes the cross-section + interior
      // below. So build the clip plane with the NEGATED section normal: it
      // keeps `-sectionNormal` (interior) and discards `+sectionNormal`
      // (near/outer).
      const clipNormal = new THREE.Vector3(-clipping.normal[0], -clipping.normal[1], -clipping.normal[2])
      const origin = new THREE.Vector3(clipping.origin[0], clipping.origin[1], clipping.origin[2])
      this.sectionClipPlane = new THREE.Plane().setFromNormalAndCoplanarPoint(clipNormal, origin)
    }
    this._reassertSectionClip()
    this._markSectionCutDirty()
  }

  /**
   * Cheap in-place update for a pure offset sweep: repositions the widget
   * overlay and, if the section is currently active, mutates the EXISTING
   * clip Plane's normal/constant — the SAME object every solid material's
   * `clippingPlanes` array already references, so the visual update needs
   * NO material touch (DESIGN §3). `plane`'s `normal`/`active` must match
   * the last `setSectionPlane` call (only `origin` may differ) — a
   * re-orientation or (de)activation goes through `setSectionPlane` instead.
   */
  updateSectionPlaneOffset(plane: SectionPlane): void {
    // Kept in sync so a geometry rebuild mid-drag (see `_resizeSectionWidget`)
    // re-sizes around the LIVE offset origin, not the stale one from the
    // last `setSectionPlane` call. A pure offset-along-normal never actually
    // changes the required (u, v) coverage (moving along the normal doesn't
    // change any point's projection onto u or v, both ⊥ normal), so this by
    // itself doesn't need to trigger a resize — see `_resizeSectionWidget`'s
    // doc comment.
    this.currentSectionPlane = plane
    if (this.sectionWidget !== null) {
      this.sectionWidget.position.set(plane.origin[0], plane.origin[1], plane.origin[2])
    }
    if (this.sectionClipPlane !== null && plane.active) {
      // Mirror `setSectionPlane`'s NEGATED-normal convention: the clip plane
      // keeps `-sectionNormal` (interior) and discards `+sectionNormal`.
      this.sectionClipPlane.normal.set(-plane.normal[0], -plane.normal[1], -plane.normal[2])
      this.sectionClipPlane.constant = -this.sectionClipPlane.normal.dot(
        new THREE.Vector3(plane.origin[0], plane.origin[1], plane.origin[2]),
      )
      // The profile moves with the plane (the one thing a sweep rebuilds).
      this._markSectionCutDirty()
    }
  }

  /**
   * Coverage rectangle (DESIGN §4: "sized to the scene bounds") for a
   * section plane at `origin`/`normal`: the visible scene's AABB corners,
   * projected into the plane's own `(u, v)` basis at `origin`, expanded by
   * `SECTION_WIDGET_COVERAGE_MARGIN` (D1: "~5% margin"). The rectangle need
   * not stay centered on `origin` — an off-center model needs an
   * off-center quad to reach every corner — so the result carries a center
   * OFFSET alongside the half-extents (see `SectionWidgetCoverage`). Falls
   * back to a symmetric `SECTION_WIDGET_MIN_HALF_EXTENT` square, centered
   * at the origin, for an empty scene or a degenerate normal.
   *
   * Walks the whole rendered scene graph (`expandByVisibleObject`) — cheap
   * enough for an on-rebuild query (placement, offset commit, geometry
   * edit) but NOT for every pointer move. `SectionPlaneTool`'s hit-test
   * instead reads the CACHED result of the last rebuild via
   * `currentSectionWidgetCoverage()`, which is free.
   */
  sectionWidgetCoverage(origin: V3, normal: V3): SectionWidgetCoverage {
    const basis = facePlaneBasis(normal)
    if (basis === null) {
      return { halfU: SECTION_WIDGET_MIN_HALF_EXTENT, halfV: SECTION_WIDGET_MIN_HALF_EXTENT, offsetU: 0, offsetV: 0 }
    }
    return this._coverageFromBasis(origin, basis.u, basis.v)
  }

  /**
   * The box-walk + `(u, v)` projection behind `sectionWidgetCoverage`,
   * taking an ALREADY-COMPUTED basis. `_rebuildSectionWidget` needs the raw
   * `(u, v)` vectors for its own geometry anyway, so it calls this directly
   * instead of `sectionWidgetCoverage` — sparing a second `facePlaneBasis`
   * call for the same normal (adversarial review tidy).
   */
  private _coverageFromBasis(origin: V3, u: V3, v: V3): SectionWidgetCoverage {
    const symmetric: SectionWidgetCoverage = {
      halfU: SECTION_WIDGET_MIN_HALF_EXTENT,
      halfV: SECTION_WIDGET_MIN_HALF_EXTENT,
      offsetU: 0,
      offsetV: 0,
    }
    const box = new THREE.Box3()
    expandByVisibleObject(box, this.objectsGroup)
    expandByVisibleObject(box, this.instancesGroup)
    if (box.isEmpty()) return symmetric

    const min = box.min
    const max = box.max
    const corners: Array<[number, number, number]> = [
      [min.x, min.y, min.z], [max.x, min.y, min.z],
      [min.x, max.y, min.z], [max.x, max.y, min.z],
      [min.x, min.y, max.z], [max.x, min.y, max.z],
      [min.x, max.y, max.z], [max.x, max.y, max.z],
    ]
    let minU = Infinity
    let maxU = -Infinity
    let minV = Infinity
    let maxV = -Infinity
    for (const [cx, cy, cz] of corners) {
      const dx = cx - origin[0]
      const dy = cy - origin[1]
      const dz = cz - origin[2]
      const pu = dx * u[0] + dy * u[1] + dz * u[2]
      const pv = dx * v[0] + dy * v[1] + dz * v[2]
      if (pu < minU) minU = pu
      if (pu > maxU) maxU = pu
      if (pv < minV) minV = pv
      if (pv > maxV) maxV = pv
    }
    const halfU = Math.max(((maxU - minU) / 2) * (1 + SECTION_WIDGET_COVERAGE_MARGIN), SECTION_WIDGET_MIN_HALF_EXTENT)
    const halfV = Math.max(((maxV - minV) / 2) * (1 + SECTION_WIDGET_COVERAGE_MARGIN), SECTION_WIDGET_MIN_HALF_EXTENT)
    return { halfU, halfV, offsetU: (minU + maxU) / 2, offsetV: (minV + maxV) / 2 }
  }

  /**
   * The coverage rectangle (half-extents + center offset, in the CURRENT
   * plane's own `(u, v)` basis) the rendered widget was last sized to, or
   * null when no section is placed. `SectionPlaneTool`'s hit-test reads
   * this on every pointer move/click instead of re-deriving it — cheap (a
   * cached field read, no scene-graph walk), and always in sync with
   * whatever the widget last resized to (D1 staleness fix), unlike a
   * construction-time snapshot that could go stale across a model edit or
   * a widget resize.
   */
  currentSectionWidgetCoverage(): SectionWidgetCoverage | null {
    return this.sectionWidgetCoverageCache
  }

  /**
   * Re-size (and re-offset) the CURRENT widget to the live visible-scene
   * bounds. Called from `_syncMaterialized` — the single choke point every
   * geometry-rebuild path (`refresh`/`refreshTouched`/`refreshInstances`)
   * and every selection/isolation path already funnels through to reassert
   * the section clip (D1 staleness fix: a model edit grows/shrinks the
   * widget on the exact same beat the clip itself gets reasserted). A
   * no-op when no section is placed. Tears down and rebuilds a handful of
   * line segments — cheap enough that no dirty-flag/debounce is needed.
   */
  private _resizeSectionWidget(): void {
    // Every geometry rebuild and hide/reveal lands here; the cut profile
    // follows the same changes.
    this._markSectionCutDirty()
    if (this.currentSectionPlane === null) return
    this._rebuildSectionWidget(this.currentSectionPlane)
  }

  // ── Section-plane test/E2E diagnostics (read-only) ──────────────────────
  // Consistent with the harness's other observe-only hooks (captureFrame,
  // getStateHash): they let a Playwright spec assert the section clip's
  // material state — the real-wiring checks unit tests can't reach — without
  // touching pixels.

  /** Whether the section widget overlay is currently built. */
  hasSectionWidget(): boolean {
    return this.sectionWidget !== null
  }

  /** The section widget's 4 rectangle corners in WORLD space (CCW), or null
   * when no section is placed. Test/E2E only — lets a spec assert the
   * widget's actual SIZE/POSITION covers the visible scene (D1) rather than
   * inferring it indirectly from the half-extent/coverage numbers alone. */
  debugSectionWidgetCorners(): V3[] | null {
    if (this.sectionWidget === null) return null
    const local = this.sectionWidget.userData.localCorners as V3[]
    const { x, y, z } = this.sectionWidget.position
    return local.map(([cx, cy, cz]) => [cx + x, cy + y, cz + z] as V3)
  }

  /** The active clip plane's world normal + constant (three.js keeps
   * `normal·p + constant >= 0`, discards `< 0`), or null when no active clip.
   * Lets a spec assert the clip SIDE (that the near/outer side is removed).
   * Test/E2E only. */
  debugSectionClipPlane(): { normal: [number, number, number]; constant: number } | null {
    const p = this.sectionClipPlane
    if (p === null) return null
    return { normal: [p.normal.x, p.normal.y, p.normal.z], constant: p.constant }
  }

  /** Number of clipping planes on the first material of `mat`. */
  private _materialClipCount(mat: THREE.Material | THREE.Material[] | undefined): number {
    if (mat === undefined) return 0
    const m = Array.isArray(mat) ? mat[0] : mat
    return m?.clippingPlanes?.length ?? 0
  }

  /**
   * Clipping-plane count on the face material of a rendered object or
   * instance — the material state a section clip lands on. For an instance:
   * the MATERIALIZED group's material when it is materialized (selected /
   * isolation-lit / preview), else its batch material. Returns -1 when the
   * node is not currently rendered at all. Test/E2E only.
   */
  debugNodeClipPlaneCount(kind: 'object' | 'instance', id: bigint): number {
    if (kind === 'object') {
      const g = this.objectGroups.get(id)
      return g === undefined ? -1 : this._materialClipCount(g.facesMesh.material)
    }
    const mg = this.instanceGroups.get(id)
    if (mg !== undefined) return this._materialClipCount(mg.facesMeshes[0]?.material)
    const rec = this.instanceRecords.get(id)
    if (rec === undefined) return -1
    // Per PLACEMENT, not per distinct member id: a repeated member's
    // placements can land in different buckets (different batches), so the
    // batch key must be computed from each placement's own bucket flags.
    for (const placement of rec.placements) {
      const key = this._batchKeyFor(placement.memberId, placement)
      const batch = key !== undefined ? this.batches.get(key) : undefined
      if (batch?.slotOf.has(id)) return this._materialClipCount(batch.mesh.material)
    }
    return -1
  }

  /** The max clipping-plane count across the section widget's own materials —
   * must always be 0 (the widget is an overlay, never clipped). Test/E2E. */
  debugSectionWidgetClipPlaneCount(): number {
    if (this.sectionWidget === null) return 0
    let max = 0
    this.sectionWidget.traverse((child) => {
      if (child instanceof THREE.Mesh || child instanceof THREE.LineSegments) {
        max = Math.max(max, this._materialClipCount(child.material))
      }
    })
    return max
  }

  /** Dispose the current widget's GPU resources (plain Mesh/LineSegments
   * geometry — hand-rolled, not `THREE.ArrowHelper`, whose line/cone
   * geometries are process-wide singletons shared across every instance and
   * must never be disposed per-use). Also drops the cached coverage
   * rectangle — the two fields track the same "is there a rendered widget"
   * lifecycle, so they are cleared together regardless of which
   * `_rebuildSectionWidget` early-return path runs. */
  private _disposeSectionWidget(): void {
    this.sectionWidgetCoverageCache = null
    if (this.sectionWidget === null) return
    this.sectionWidget.traverse((child) => {
      if (child instanceof THREE.Mesh || child instanceof THREE.LineSegments) {
        child.geometry.dispose()
        if (child.material instanceof THREE.Material) child.material.dispose()
      }
    })
    this.sectionGroup.remove(this.sectionWidget)
    this.sectionWidget = null
  }

  /** Rebuild the widget overlay for `plane` (or remove it, for null): a
   * translucent framed rectangle in-plane, sized+offset via
   * `sectionWidgetCoverage` to fully surround the visible scene (D1), plus
   * a short normal arrow — solid outline/brighter fill while active,
   * dashed/dimmer while inactive (DESIGN §4). The whole group sits at
   * `plane.origin` with NO rotation applied; every child vertex is instead
   * authored directly in world-direction offsets along the plane's own
   * (u, v, normal) basis, so `updateSectionPlaneOffset`'s cheap path can
   * reposition it with a single `.position.set` (mirrors SliceTool's
   * preview-quad construction) — the rectangle's OWN center offset within
   * that basis (uv-offset, not necessarily [0,0]) travels with it for free
   * since it's baked into these local vertex offsets, not into the group
   * transform. */
  private _rebuildSectionWidget(plane: SectionPlane | null): void {
    this._disposeSectionWidget()
    if (plane === null) return

    const basis = facePlaneBasis(plane.normal)
    if (basis === null) return
    const { u, v } = basis
    const coverage = this._coverageFromBasis(plane.origin, u, v)
    this.sectionWidgetCoverageCache = coverage
    const { halfU, halfV, offsetU, offsetV } = coverage
    // Representative scale for the dash pattern and arrow, which have no
    // natural notion of separate U/V sizes — the smaller half-extent keeps
    // both readable even when the rectangle is far from square.
    const minHalf = Math.min(halfU, halfV)

    const corners: Array<[number, number]> = [
      [offsetU - halfU, offsetV - halfV],
      [offsetU + halfU, offsetV - halfV],
      [offsetU + halfU, offsetV + halfV],
      [offsetU - halfU, offsetV + halfV],
    ]
    const toWorldOffset = ([cu, cv]: [number, number]): V3 => [
      u[0] * cu + v[0] * cv,
      u[1] * cu + v[1] * cv,
      u[2] * cu + v[2] * cv,
    ]
    const worldCorners = corners.map(toWorldOffset)

    // Fill — two triangles, translucent, never depth-writing (a glass pane
    // must not occlude geometry behind it in the depth buffer).
    const tri1 = [worldCorners[0], worldCorners[1], worldCorners[2]]
    const tri2 = [worldCorners[0], worldCorners[2], worldCorners[3]]
    const fillPts = new Float32Array(18)
    let i = 0
    for (const p of [...tri1, ...tri2]) {
      fillPts[i++] = p[0]; fillPts[i++] = p[1]; fillPts[i++] = p[2]
    }
    const fillGeo = new THREE.BufferGeometry()
    fillGeo.setAttribute('position', new THREE.BufferAttribute(fillPts, 3))
    const fillMat = new THREE.MeshBasicMaterial({
      color: SECTION_WIDGET_COLOR,
      transparent: true,
      opacity: plane.active ? SECTION_WIDGET_FILL_OPACITY_ACTIVE : SECTION_WIDGET_FILL_OPACITY_INACTIVE,
      side: THREE.DoubleSide,
      depthWrite: false,
    })
    const fillMesh = new THREE.Mesh(fillGeo, fillMat)

    // Outline — 4 independent segments (not a LineLoop) so a dashed material
    // can `computeLineDistances()` over them; consecutive segments share a
    // vertex at each corner, so the dash pattern still flows continuously
    // around the whole rectangle.
    const outlinePts: number[] = []
    for (let k = 0; k < 4; k++) {
      const a = worldCorners[k]
      const b = worldCorners[(k + 1) % 4]
      outlinePts.push(a[0], a[1], a[2], b[0], b[1], b[2])
    }
    const outlineGeo = new THREE.BufferGeometry()
    outlineGeo.setAttribute('position', new THREE.BufferAttribute(new Float32Array(outlinePts), 3))
    let outline: THREE.LineSegments
    if (plane.active) {
      outline = new THREE.LineSegments(outlineGeo, new THREE.LineBasicMaterial({ color: SECTION_WIDGET_COLOR }))
    } else {
      const dashMat = new THREE.LineDashedMaterial({
        color: SECTION_WIDGET_COLOR,
        dashSize: Math.max(minHalf * 0.08, 0.02),
        gapSize: Math.max(minHalf * 0.05, 0.015),
        transparent: true,
        opacity: SECTION_WIDGET_OUTLINE_OPACITY_INACTIVE,
      })
      outline = new THREE.LineSegments(outlineGeo, dashMat)
      outline.computeLineDistances()
    }

    // Normal arrow — hand-rolled (see `_disposeSectionWidget`'s doc comment
    // for why not `THREE.ArrowHelper`): a shaft along the section normal plus
    // a 4-stroke cross-shaped head (readable from any viewing angle, unlike a
    // flat 2-stroke arrowhead which can foreshorten to a line). It points
    // along `+plane.normal` — the near/outer side the clip REMOVES — so it
    // reads as "material this way is cut away" (the clip keeps the opposite,
    // interior side; see `setSectionPlane`).
    const arrowLen = Math.min(Math.max(minHalf * 0.35, 0.1), minHalf)
    const headLen = arrowLen * 0.3
    const headWidth = arrowLen * 0.18
    const n = plane.normal
    const tip: V3 = [n[0] * arrowLen, n[1] * arrowLen, n[2] * arrowLen]
    const back: V3 = [tip[0] - n[0] * headLen, tip[1] - n[1] * headLen, tip[2] - n[2] * headLen]
    const headPts: V3[] = [
      [back[0] + u[0] * headWidth, back[1] + u[1] * headWidth, back[2] + u[2] * headWidth],
      [back[0] - u[0] * headWidth, back[1] - u[1] * headWidth, back[2] - u[2] * headWidth],
      [back[0] + v[0] * headWidth, back[1] + v[1] * headWidth, back[2] + v[2] * headWidth],
      [back[0] - v[0] * headWidth, back[1] - v[1] * headWidth, back[2] - v[2] * headWidth],
    ]
    const arrowSegs: number[] = [0, 0, 0, tip[0], tip[1], tip[2]]
    for (const p of headPts) {
      arrowSegs.push(tip[0], tip[1], tip[2], p[0], p[1], p[2])
    }
    const arrowGeo = new THREE.BufferGeometry()
    arrowGeo.setAttribute('position', new THREE.BufferAttribute(new Float32Array(arrowSegs), 3))
    const arrowMat = new THREE.LineBasicMaterial({
      color: SECTION_WIDGET_COLOR,
      transparent: !plane.active,
      opacity: plane.active ? 1 : SECTION_WIDGET_OUTLINE_OPACITY_INACTIVE,
    })
    const arrow = new THREE.LineSegments(arrowGeo, arrowMat)

    const group = new THREE.Group()
    group.name = 'SectionWidget'
    group.add(fillMesh)
    group.add(outline)
    group.add(arrow)
    group.position.set(plane.origin[0], plane.origin[1], plane.origin[2])
    // Rectangle corners in LOCAL (group-relative) space, for
    // `debugSectionWidgetCorners()` — test/E2E only, so a plain stash on
    // userData rather than a dedicated field.
    group.userData.localCorners = worldCorners

    this.sectionGroup.add(group)
    this.sectionWidget = group
  }

  /** The theme-tuned dim opacity for whatever is NOT the active editing
   *  context — read the same way the rest of the renderer reads theme
   *  (`env.theme`, asked at each use). */
  private _dimOpacity(): number {
    return CONTEXT_DIM_OPACITY[this.env.theme()]
  }

  private _applyIsolation(): void {
    const dim = this._dimOpacity()
    for (const [id, g] of this.objectGroups) {
      const dimmed = this.activeLitSet !== null && !this.activeLitSet.has(id)
      this._setObjectOpacity(g, dimmed ? dim : 1)
    }
    this._applyInstanceIsolation()
    this._applySketchIsolation()
  }

  private _applyInstanceIsolation(): void {
    // Batched placements are never individually lit (a lit instance
    // materializes out of its batch in `_syncMaterialized`), so batch
    // dimming is uniform: dim whenever any editing context is active.
    const anyContextActive = this.activeLitSet !== null || this.activeLitInstanceSet !== null
    const dim = this._dimOpacity()
    for (const batch of this.batches.values()) {
      this._setBatchOpacity(batch, anyContextActive ? dim : 1)
    }
    for (const [id, g] of this.instanceGroups) {
      // The instance actually being edited (component-edit-parity.md
      // Finding 2) stays fully lit even though SOME context is active —
      // the bug this replaces dimmed every instance, edited one included,
      // the moment any context (`activeLitSet` is non-null for an instance
      // context too — it also carries the definition's member OBJECT ids
      // for the world-object loop above) was active at all.
      const isLit = this.activeLitInstanceSet !== null && this.activeLitInstanceSet.has(id)
      const dimmed = anyContextActive && !isLit
      this._setInstanceOpacity(g, dimmed ? dim : 1)
    }
  }

  /**
   * Whole-model render mode (View > X-ray / Wireframe), per window and never
   * saved. Read by `_applyFaceMat`, the one place a solid face material's
   * opacity / transparent / depthWrite / colorWrite are decided, so isolation
   * dimming, shop-mode fades and per-material alpha all compose with it.
   */
  private renderMode: RenderMode = 'shaded'
  /** The theme the plain edge color was last chosen for (`setEdgeTheme`). */
  private edgeTheme: 'light' | 'dark'

  getRenderMode(): RenderMode {
    return this.renderMode
  }

  /** Switch the whole-model render mode. Re-applies every face material in
   *  place (no geometry rebuild) and recolors plain edges for the mode. */
  setRenderMode(mode: RenderMode): void {
    if (mode === this.renderMode) return
    const before = this._edgeColor()
    this.renderMode = mode
    this._applyIsolation()
    this._applyFilmMode()
    if (this._edgeColor() !== before) this._recolorPlainEdges()
  }

  /** Follow the applied theme for the plain edge color (see `edgeColorFor`).
   *  Cheap when nothing changed, so the viewport calls it every frame with
   *  the theme it applies to annotations. */
  setEdgeTheme(theme: 'light' | 'dark'): void {
    if (theme === this.edgeTheme) return
    const before = this._edgeColor()
    this.edgeTheme = theme
    if (this._edgeColor() !== before) this._recolorPlainEdges()
    this._recolorDrawing()
  }

  /** Read the `--draw-*` theme tokens (fallbacks outside a DOM). */
  private _readDrawColors(): DrawColors {
    return {
      free: readPreviewTint('--draw-free', DRAW_FREE_FALLBACK),
      freeFill: readPreviewTint('--draw-free-fill', DRAW_FREE_FILL_FALLBACK),
      attached: readPreviewTint('--draw-attached', DRAW_ATTACHED_FALLBACK),
      attachedFill: readPreviewTint('--draw-attached-fill', DRAW_ATTACHED_FILL_FALLBACK),
    }
  }

  private _drawColor(kind: DrawKind, fill: boolean): number {
    if (kind === 'plain') return this._edgeColor()
    const c = this.drawColors
    return kind === 'free' ? (fill ? c.freeFill : c.free) : fill ? c.attachedFill : c.attached
  }

  /** One fat sketch-line batch in the free (blue) or attached (orange) ink. */
  private _drawLine(positions: number[], kind: DrawKind): LineSegments2 {
    // Fat lines (LineSegments2) — a plain THREE.LineSegments ignores
    // `linewidth` on WebGL and renders 1px. `transparent: true` so the
    // sketch-isolation fade can animate opacity. Resolution is kept current
    // by the fat-line registry (makeFatSegments registers the material).
    const line = this.fatLines.makeSegments(new Float32Array(positions), this._sketchLineStyle(kind))
    ;(line.material as THREE.Material).userData.drawKind = kind
    return line
  }

  private _sketchLineStyle(kind: DrawKind): FatSegmentsOpts {
    return {
      color: this._drawColor(kind, false),
      widthPx: kind === 'plain' ? PLAIN_LINE_WIDTH_PX : SKETCH_LINE_WIDTH_PX,
      transparent: true,
      depthBias: DEPTH_BIAS.SKETCH_LINE,
    }
  }

  /** The material of a definition drawing's lines (`defDrawing.ts` patches
   *  its shaders): `_drawLine`'s style, from the same fat-line context. */
  private _makeDefLineMaterial(kind: DrawKind): LineMaterial {
    const mat = this.fatLines.makeMaterial(this._sketchLineStyle(kind))
    mat.userData.drawKind = kind
    return mat
  }

  /** Whether `sketch`'s edges are owned by an Object (part of a solid's
   *  face: orange) rather than free (world, detached, group-held, member). */
  private _sketchDrawKind(sketch: bigint): DrawKind {
    const fn = (this.wasmScene as { sketch_is_imported?: (s: bigint) => boolean }).sketch_is_imported
    const imported = fn !== undefined && fn.call(this.wasmScene, sketch)
    return drawKindFor(imported, this._sketchIsAttached(sketch))
  }

  /** Whether a sketch of this draw kind is built at all: attached sketches
   *  only when the environment asks for them (`attachedSketches`). */
  private _drawsSketchKind(kind: DrawKind): boolean {
    return kind !== 'attached' || this.env.attachedSketches
  }

  private _sketchIsAttached(sketch: bigint): boolean {
    const fn = (this.wasmScene as { sketch_owner_object?: (s: bigint) => bigint | undefined }).sketch_owner_object
    return fn !== undefined && fn.call(this.wasmScene, sketch) !== undefined
  }

  /** Re-read the draw tokens and recolor every drawing material in place
   *  (a theme switch changes them; geometry is untouched). */
  private _recolorDrawing(): void {
    this._recolorPlainDrawing()
    const next = this._readDrawColors()
    const c = this.drawColors
    if (next.free === c.free && next.freeFill === c.freeFill && next.attached === c.attached && next.attachedFill === c.attachedFill) return
    this.drawColors = next
    const paint = (obj: THREE.Object3D | null): void => {
      if (obj === null) return
      const mat = (obj as THREE.Mesh).material as THREE.Material | undefined
      const kind = mat?.userData.drawKind as DrawKind | undefined
      if (mat === undefined || kind === undefined) return
      ;(mat as THREE.MeshBasicMaterial).color.setHex(this._drawColor(kind, !(obj instanceof LineSegments2)))
    }
    paint(this.sketchLines)
    paint(this.sketchLinesAttached)
    for (const mesh of this.sketchRegionMeshes.values()) paint(mesh)
    for (const mat of this._defLineMaterials()) {
      const kind = mat.userData.drawKind as DrawKind
      if (kind !== 'plain') mat.color.setHex(this._drawColor(kind, false))
    }
    for (const mesh of this._defFillMeshes()) paint(mesh)
    for (const g of this.objectGroups.values()) if (g.imprints !== null) for (const child of g.imprints.children) paint(child)
  }

  /** Imported (plain) sketch lines follow the edge colour, not the draw tokens. */
  private _recolorPlainDrawing(): void {
    const hex = this._edgeColor()
    const paint = (line: LineSegments2 | null): void => {
      if (line !== null) (line.material as LineMaterial).color.setHex(hex)
    }
    paint(this.sketchLinesPlain)
    for (const mat of this._defLineMaterials()) {
      if (mat.userData.drawKind === 'plain') mat.color.setHex(hex)
    }
  }

  /** The plain (unselected) edge color right now. */
  private _edgeColor(): number {
    return edgeColorFor(this.renderMode, this.edgeTheme)
  }

  /** Re-apply edge colors everywhere after the plain color changed;
   *  selection orange stays where it is. */
  private _recolorPlainEdges(): void {
    const plain = this._edgeColor()
    this._recolorPlainDrawing()
    for (const batch of this.batches.values()) {
      ;(batch.edges.material as THREE.LineBasicMaterial).color.setHex(plain)
    }
    const selectedObjects = new Set(this.selectedObjectIds)
    for (const id of this.objectGroups.keys()) this._applyObjectColors(id, selectedObjects.has(id))
    for (const id of this.instanceGroups.keys()) {
      if (id === this.selectedMemberInstance) this._applyInstanceMemberColors(id)
      else this._applyInstanceColors(id, this.selectedInstanceIds.includes(id))
    }
  }

  /** Sketch-region fills and imprint overlays are translucent films over
   *  their host faces. Wireframe removes the faces, so the films go too
   *  (they would float with nothing under them); X-ray keeps the faces, so it
   *  keeps the films. */
  private _filmsDrawn(): boolean {
    return this.renderMode !== 'wireframe'
  }

  private _applyFilmMode(): void {
    const on = this._filmsDrawn()
    const set = (mesh: THREE.Mesh): void => {
      ;(mesh.material as THREE.Material).colorWrite = on
    }
    for (const mesh of this.sketchRegionMeshes.values()) set(mesh)
    for (const mesh of this._defFillMeshes()) set(mesh)
    for (const g of this.objectGroups.values()) {
      if (g.imprints === null) continue
      // LineSegments2 is a Mesh too: the imprint's ink lines stay drawn.
      for (const child of g.imprints.children) if (child instanceof THREE.Mesh && !(child instanceof LineSegments2)) set(child)
    }
  }

  /**
   * Apply opacity for one solid face material. `factor` is the dim / fade
   * multiplier from isolation or shop mode. X-ray multiplies `XRAY_FACE_OPACITY`
   * in and turns depth write off (so edges and hidden geometry read through);
   * wireframe writes neither color nor depth, so faces vanish and do not hide
   * edges. Picking follows the mode in the kernel (`Scene.set_render_mode`).
   */
  private _applyFaceMat(m: THREE.Material, factor: number): void {
    const base = (m.userData.baseOpacity as number | undefined) ?? 1
    const viewFade = factor * (this.renderMode === 'xray' ? XRAY_FACE_OPACITY : 1)
    // The view's share of the opacity, apart from the material's own: what a
    // reflection fades by.
    if (m.userData.kind === 'standard') m.userData.viewFade = viewFade
    const eff = viewFade * base
    m.opacity = eff
    // three compiles an OPAQUE variant (alpha forced to 1) of a material
    // that is not `transparent`, so flipping the flag needs a recompile.
    const transparent = eff < 1
    if (m.transparent !== transparent) {
      m.transparent = transparent
      m.needsUpdate = true
    }
    m.depthWrite = eff >= 1 && this.renderMode === 'shaded'
    m.colorWrite = this.renderMode !== 'wireframe'
  }

  private _setBatchOpacity(batch: MemberBatch, opacity: number): void {
    const setFaceMatOpacity = (m: THREE.Material) => this._applyFaceMat(m, opacity)
    const mat = batch.mesh.material
    if (Array.isArray(mat)) {
      for (const m of mat) {
        setFaceMatOpacity(m as THREE.Material)
      }
    } else {
      setFaceMatOpacity(mat as THREE.Material)
    }
    const edgeMat = batch.edges.material as THREE.LineBasicMaterial
    edgeMat.opacity = opacity
    edgeMat.transparent = opacity < 1
    if (batch.tangent !== null) {
      ;(batch.tangent.material as THREE.LineBasicMaterial).opacity = opacity * TANGENT_EDGE_OPACITY
    }
  }

  private _setInstanceOpacity(g: InstanceMeshGroup, opacity: number): void {
    g.facesMeshes.forEach((mesh, i) => {
      // Isolation fades the members that are only context.
      const factor = this._isolationMemberFactor(g.instanceId, g.memberIds[i])
      const op = opacity * factor
      const setFaceMatOpacity = (m: THREE.Material) => this._applyFaceMat(m, op)
      const mat = mesh.material
      if (Array.isArray(mat)) {
        for (const m of mat) {
          setFaceMatOpacity(m as THREE.Material)
        }
      } else {
        setFaceMatOpacity(mat as THREE.Material)
      }
      const edgeMat = g.edgesLines[i].material as THREE.LineBasicMaterial
      edgeMat.opacity = op
      edgeMat.transparent = op < 1
      const tangent = g.tangentLines[i]
      if (tangent !== null) (tangent.material as THREE.LineBasicMaterial).opacity = op * TANGENT_EDGE_OPACITY
    })
  }

  private _setObjectOpacity(g: ObjectMeshGroup, baseOpacity: number): void {
    this.worldBatches.touch(g.objectId)
    const opacity = baseOpacity * (this.isolationFade?.objects.has(g.objectId) ? ISOLATION_FADE_OPACITY : 1)
    const mat = g.facesMesh.material
    const setFaceMatOpacity = (m: THREE.Material) => this._applyFaceMat(m, opacity)
    if (Array.isArray(mat)) {
      for (const m of mat) {
        setFaceMatOpacity(m as THREE.Material)
      }
    } else {
      setFaceMatOpacity(mat as THREE.Material)
    }
    const edgeMat = g.edgesLines.material as THREE.LineBasicMaterial
    edgeMat.opacity = opacity
    edgeMat.transparent = opacity < 1
    if (g.tangentLines !== null) {
      ;(g.tangentLines.material as THREE.LineBasicMaterial).opacity = opacity * TANGENT_EDGE_OPACITY
    }
  }

  /**
   * Fade WORLD sketch lines + region fills whenever any editing context is
   * active (a world sketch is never itself "the thing being edited" from
   * inside an object/group/instance context), and fade each instance's
   * definition-owned drawing the same way its instance's member objects fade — full
   * contrast for the instance actually being edited, light dim for every
   * other instance's (component-edit-parity.md Finding 2: "sketches inside
   * the context render full-contrast").
   */
  private _applySketchIsolation(): void {
    const anyContextActive = this.activeLitSet !== null || this.activeLitInstanceSet !== null
    const dim = this._dimOpacity()
    for (const lines of [this.sketchLines, this.sketchLinesAttached, this.sketchLinesPlain]) {
      if (lines === null) continue
      const mat = lines.material as LineMaterial
      mat.opacity = anyContextActive ? dim : 1
      mat.transparent = anyContextActive
    }
    for (const mesh of this.sketchRegionMeshes.values()) {
      const mat = mesh.material as THREE.MeshBasicMaterial
      mat.opacity = anyContextActive ? dim * 0.5 : SKETCH_REGION_OPACITY
    }
    this._writeDefDrawingState()
  }

  private _applyObjectColors(objectId: bigint, selected: boolean): void {
    const g = this.objectGroups.get(objectId)
    if (g === undefined) return

    // Face fill is owned by material color — only edge color changes for selection.
    this.worldBatches.touch(objectId)
    const edgeColor = selected ? this._selectedColor('object', objectId) : this._edgeColor()
    const edgeMat = g.edgesLines.material as THREE.LineBasicMaterial
    edgeMat.color.setHex(edgeColor)
    if (g.tangentLines !== null) (g.tangentLines.material as THREE.LineBasicMaterial).color.setHex(edgeColor)
  }

  private _applyInstanceColors(instanceId: bigint, selected: boolean): void {
    const g = this.instanceGroups.get(instanceId)
    if (g === undefined) return
    // Face fill is owned by material color — only edge color changes for
    // selection (and for the Paint tool's hovered placement).
    const edgeColor = selected
      ? this._selectedColor('instance', instanceId)
      : instanceId === this.hoveredInstance
        ? EDGE_COLOR_HOVER
        : this._edgeColor()
    for (const lines of g.edgesLines) {
      ;(lines.material as THREE.LineBasicMaterial).color.setHex(edgeColor)
    }
    for (const lines of g.tangentLines) {
      if (lines !== null) (lines.material as THREE.LineBasicMaterial).color.setHex(edgeColor)
    }
  }

  private _applyInstanceMemberColors(instanceId: bigint): void {
    const g = this.instanceGroups.get(instanceId)
    if (g === undefined) return
    const selected = instanceId === this.selectedMemberInstance
      ? new Set(this.selectedMemberIds)
      : new Set<bigint>()
    const wholeInstanceSelected = this.selectedInstanceIds.includes(instanceId)
    // A whole selected placement of a locked shape draws red; members being
    // edited are never frozen, so they keep the usual selection color.
    const wholeColor = wholeInstanceSelected ? this._selectedColor('instance', instanceId) : EDGE_COLOR_SELECTED
    for (let i = 0; i < g.edgesLines.length; i++) {
      const highlighted = wholeInstanceSelected || selected.has(g.memberIds[i])
      const color = wholeInstanceSelected ? wholeColor : EDGE_COLOR_SELECTED
      ;(g.edgesLines[i].material as THREE.LineBasicMaterial).color.setHex(
        highlighted ? color : this._edgeColor(),
      )
      const t = g.tangentLines[i]
      if (t !== null) (t.material as THREE.LineBasicMaterial).color.setHex(highlighted ? color : EDGE_COLOR)
    }
  }

  clearSketchRegion(): void {
    this._clearSketchRegions()
  }

  /**
   * Outline the placement the Paint tool would paint (`null` clears it):
   * the placement draws out of its batch with hover-colored edges, the
   * same per-instance path a selection uses.
   */
  setHoveredInstance(instanceId: bigint | null): void {
    if (instanceId === this.hoveredInstance) return
    const prev = this.hoveredInstance
    this.hoveredInstance = instanceId
    this._syncMaterialized()
    if (prev !== null) this._applyInstanceColors(prev, this.selectedInstanceIds.includes(prev))
    if (instanceId !== null) {
      this._applyInstanceColors(instanceId, this.selectedInstanceIds.includes(instanceId))
    }
  }

  /** The material each placement of `instanceId` inherits, as rendered
   * (`NO_INHERITED` for none), or null when it is not rendered. Test/E2E. */
  debugInstanceInherited(instanceId: bigint): bigint[] | null {
    const rec = this.instanceRecords.get(instanceId)
    return rec === undefined ? null : rec.placements.map((p) => p.inherited)
  }

  /** The placement `setHoveredInstance` outlines, or null. Test/E2E. */
  getHoveredInstance(): bigint | null {
    return this.hoveredInstance
  }

  /**
   * Look up the rendered THREE.Group for a given instance id (for preview
   * cloning in transform tools), MATERIALIZING the placement out of its batch
   * on demand — the commit's refresh restores it. Returns null if the
   * instance is not rendered.
   */
  getInstanceGroup(instanceId: bigint): THREE.Group | null {
    const existing = this.instanceGroups.get(instanceId)
    if (existing !== undefined) return existing.group
    if (!this.instanceRecords.has(instanceId)) return null
    this.previewMaterialized.add(instanceId)
    this._materialize(instanceId)
    // This path materializes on demand WITHOUT going through
    // `_syncMaterialized`, so the freshly built (unclipped) materials must
    // pick up an active section here explicitly (used by transform-tool live
    // previews and marquee hit-testing — see the callers in Viewport.tsx).
    this._reassertSectionClip()
    return this.instanceGroups.get(instanceId)?.group ?? null
  }

  /**
   * Face geometry of one placement's shown members for screen-space hit
   * testing, read straight from the shared member cache. Unlike
   * `getInstanceGroup` this never materializes the placement out of its batch
   * (a marquee over a brick wall would otherwise pull thousands of placements
   * out of their batches and rebuild materials for each). `matrixWorld`
   * composes the outer pose with the member's local pose. `onlyMember`
   * limits the parts to one definition member. Null when the instance is
   * not rendered.
   */
  instanceFaceParts(instanceId: bigint, onlyMember?: bigint): { positions: Float32Array; indices: Uint32Array; matrixWorld: THREE.Matrix4 }[] | null {
    const rec = this.instanceRecords.get(instanceId)
    if (rec === undefined) return null
    const outer = new THREE.Matrix4().multiplyMatrices(this.instancesGroup.matrixWorld, rec.matrix)
    const parts: { positions: Float32Array; indices: Uint32Array; matrixWorld: THREE.Matrix4 }[] = []
    for (const placement of rec.placements) {
      if (!placement.shown) continue
      if (onlyMember !== undefined && placement.memberId !== onlyMember) continue
      const cached = this._getMemberGeometry(placement.memberId, placement.inherited)
      parts.push({
        positions: cached.positions,
        indices: cached.indices,
        matrixWorld: new THREE.Matrix4().multiplyMatrices(outer, placement.localMatrix),
      })
    }
    return parts
  }

  /** The rendered group for one object id — map-backed, unlike a name walk
   * over `objectsGroup` (marquee hit-testing calls this per candidate). */
  getObjectGroup(objectId: bigint): THREE.Group | null {
    return this.objectGroups.get(objectId)?.group ?? null
  }

  /**
   * Hides `faceIds` of a world object while the Fillet tool previews what
   * replaces them. The object's index buffer is rebuilt without the
   * triangles whose first vertex falls in a masked face's vertex range (the
   * ranges come from `face_mesh_range`); the original buffer and groups are
   * kept for `clearFaceMask`. The rebuild runs only when the masked set
   * changes — it is constant while the size changes for one pick.
   *
   * Best-effort: returns false (nothing masked) for an object that is not a
   * plain world object here, or when its index buffer holds more than
   * `maxTriangles` triangles (the caller then draws its patch over the
   * object with a depth offset instead). Returns true when the mask is in
   * place.
   */
  setFaceMask(objectId: bigint, faceIds: readonly bigint[], maxTriangles: number): boolean {
    const wg = this.objectGroups.get(objectId)
    if (wg === undefined) return false
    this.worldBatches.touch(objectId)
    const geo = wg.facesMesh.geometry
    let entry = this.faceMasks.get(objectId)
    const current = geo.getIndex()
    if (current === null) return false
    if (entry === undefined && current.count / 3 > maxTriangles) return false
    const key = faceIds.map((f) => f.toString()).join(',')
    if (entry !== undefined && entry.key === key) return true
    if (entry === undefined) {
      entry = {
        index: current,
        groups: geo.groups.map((g) => ({ start: g.start, count: g.count, materialIndex: g.materialIndex ?? 0 })),
        key,
      }
      this.faceMasks.set(objectId, entry)
    }
    const vertexCount = (geo.getAttribute('position') as THREE.BufferAttribute).count
    const masked = new Uint8Array(vertexCount)
    for (const f of faceIds) {
      const range = this.wasmScene.face_mesh_range?.(objectId, f)
      if (range === undefined) {
        // A face the mesh does not know: leave everything unmasked so the
        // caller draws its patch with the depth offset instead.
        this.faceMasks.delete(objectId)
        geo.setIndex(entry.index)
        geo.clearGroups()
        for (const g of entry.groups) geo.addGroup(g.start, g.count, g.materialIndex)
        return false
      }
      masked.fill(1, range[0], Math.min(vertexCount, range[0] + range[1]))
    }
    const src = entry.index.array as ArrayLike<number>
    const out = new Uint32Array(src.length)
    let n = 0
    const groups: { start: number; count: number; materialIndex: number }[] = []
    for (const g of entry.groups) {
      const start = n
      const end = Math.min(src.length, g.start + g.count)
      for (let i = g.start; i + 3 <= end; i += 3) {
        if (masked[src[i]] === 1) continue
        out[n++] = src[i]
        out[n++] = src[i + 1]
        out[n++] = src[i + 2]
      }
      groups.push({ start, count: n - start, materialIndex: g.materialIndex })
    }
    entry.key = key
    geo.setIndex(new THREE.BufferAttribute(out.slice(0, n), 1))
    geo.clearGroups()
    for (const g of groups) geo.addGroup(g.start, g.count, g.materialIndex)
    return true
  }

  /**
   * Where a leaf member is drawn under `instanceId`: the outer instance pose
   * times the placement's definition-local pose (identity for a flat
   * definition), as a row-major 3x4. `undefined` when the instance has no
   * placement of that member (the caller falls back to the instance pose);
   * `null` when the member is placed more than once at different poses, since
   * the pick names only the instance and a cue must not guess which copy
   * (a missing cue beats a misplaced one).
   */
  memberPlacementPose(memberId: bigint, instanceId: bigint): number[] | null | undefined {
    const rec = this.instanceRecords.get(instanceId)
    if (rec === undefined) return undefined
    let local: THREE.Matrix4 | null = null
    for (const placement of rec.placements) {
      if (placement.memberId !== memberId || !placement.shown) continue
      if (local === null) local = placement.localMatrix
      else if (!local.equals(placement.localMatrix)) return null
    }
    if (local === null) return undefined
    const e = new THREE.Matrix4().multiplyMatrices(rec.matrix, local).elements
    // Column-major 4x4 to the row-major 3x4 `mapThroughPose` takes.
    return [e[0], e[4], e[8], e[12], e[1], e[5], e[9], e[13], e[2], e[6], e[10], e[14]]
  }

  /**
   * The triangles of one object face as drawn right now, flat `x,y,z`
   * triples in WORLD space, for the face cue (`FaceCueLayer`). The
   * `[base, count]` vertex range comes from `face_mesh_range`; the positions
   * are copied out of the buffers the renderer already holds: the object's
   * own geometry for a world object, or the shared member cache for a
   * component member (definition-local, mapped through `instanceId`'s pose).
   * `null` for anything it cannot answer (a stale handle, a hidden or
   * un-drawn object, a range over the cue's vertex cap): the cue then draws
   * the outline alone, or nothing.
   */
  faceTrianglePositions(objectId: bigint, faceId: bigint, instanceId: bigint | null): Float32Array | null {
    const range = this.wasmScene.face_mesh_range?.(objectId, faceId)
    if (range === undefined) return null
    const base = range[0]
    const count = range[1]
    if (instanceId === null || !this.memberGeometryCache.has(objectId)) {
      const wg = this.objectGroups.get(objectId)
      if (wg === undefined) return null
      const geo = wg.facesMesh.geometry
      const pos = geo.getAttribute('position') as THREE.BufferAttribute | undefined
      const index = geo.getIndex()
      if (pos === undefined || index === null) return null
      const tris = trianglesInVertexRange(pos.array as ArrayLike<number>, index.array as ArrayLike<number>, base, count)
      if (tris === null) return null
      wg.facesMesh.updateWorldMatrix(true, false)
      const m = wg.facesMesh.matrixWorld
      if (m.equals(new THREE.Matrix4())) return tris
      // Column-major 4x4 to the row-major 3x4 `mapThroughPose` takes.
      const e = m.elements
      return mapThroughPose(tris, [e[0], e[4], e[8], e[12], e[1], e[5], e[9], e[13], e[2], e[6], e[10], e[14]])
    }
    // The member is drawn at its PLACEMENT's pose, not the outer instance's.
    const placed = this.memberPlacementPose(objectId, instanceId)
    if (placed === null) return null
    const pose = placed ?? this.wasmScene.instance_pose(instanceId)
    const cached = this.memberGeometryCache.get(objectId)?.values().next().value
    if (pose === undefined || cached === undefined) return null
    const tris = trianglesInVertexRange(cached.positions, cached.indices, base, count)
    return tris === null ? null : mapThroughPose(tris, pose)
  }

  /**
   * The triangles of one sketch region, flat `x,y,z` triples in WORLD space,
   * for the face cue: the region's own fill mesh when it has one (a world
   * sketch), otherwise a triangulation of `region_boundary` (a definition-
   * owned sketch's is definition-local, mapped through `instanceId`'s pose).
   * `null` for a stale region or a degenerate loop.
   */
  regionTrianglePositions(sketchId: bigint, regionId: bigint, instanceId: bigint | null): Float32Array | null {
    if (instanceId === null) {
      const mesh = this.sketchRegionMeshes.get(`${sketchId}:${regionId}`)
      const pos = mesh?.geometry.getAttribute('position') as THREE.BufferAttribute | undefined
      if (pos !== undefined) return new Float32Array(pos.array as ArrayLike<number>)
    }
    const tris = triangulatePlanarLoop(this.wasmScene.region_boundary(sketchId, regionId))
    if (tris === null) return null
    if (instanceId === null) return new Float32Array(tris)
    const pose = this.wasmScene.instance_pose(instanceId)
    return pose === undefined ? null : mapThroughPose(tris, pose)
  }

  /** Undoes `setFaceMask`: the object draws its full index buffer again. */
  clearFaceMask(objectId: bigint): void {
    const entry = this.faceMasks.get(objectId)
    if (entry === undefined) return
    this.faceMasks.delete(objectId)
    const wg = this.objectGroups.get(objectId)
    if (wg === undefined) return
    this.worldBatches.touch(objectId)
    const geo = wg.facesMesh.geometry
    geo.setIndex(entry.index)
    geo.clearGroups()
    for (const g of entry.groups) geo.addGroup(g.start, g.count, g.materialIndex)
  }

  /**
   * Live-preview patch target for the Position Texture tool (paint-tool
   * design §3): recomputes `face`'s UV sub-range under a CANDIDATE frame and
   * writes it directly into the already-rendered `uv` attribute(s), in
   * place — no re-tessellation, no wasm mesh re-fetch. The frame isn't
   * committed to the document until the gesture ends (Enter/click-away), so
   * this only ever touches renderer-local buffers.
   *
   * `face_mesh_range` (a lookup into the face ranges the kernel kept from
   * the tessellation that drew the object, not a re-tessellation while
   * those are warm) gives the `[base, count]` vertex range; the
   * source positions are read straight out of whatever is ALREADY uploaded
   * (the object's own geometry for a world object, or the member's shared
   * cache for a component member — the same shared `Float32Array` every
   * batch/materialized-instance mesh of that member wraps, so mutating it
   * once and flagging each attribute's `needsUpdate` covers every placement).
   * A stale object/face (e.g. the gesture's target vanished mid-drag) is a
   * silent no-op — same posture as a hover-pick miss elsewhere in the tools.
   *
   * Reading `positions` from the already-f32 render buffer (rather than the
   * kernel's f64 source) bounds this preview's precision at large distances
   * from the origin — see `writeFrameUvs`'s doc comment (uvFrameMath.ts) for
   * the exact bound; the COMMITTED result this patches over on
   * Enter/click-away is unaffected.
   */
  previewFaceUv(objectId: bigint, faceId: bigint, frame: UvFrameComponents): void {
    const range = this.wasmScene.face_mesh_range?.(objectId, faceId)
    if (range === undefined) return
    const base = range[0]
    const count = range[1]

    const wg = this.objectGroups.get(objectId)
    if (wg !== undefined) {
      this.worldBatches.touch(objectId)
      const posAttr = wg.facesMesh.geometry.getAttribute('position') as THREE.BufferAttribute
      const uvAttr = wg.facesMesh.geometry.getAttribute('uv') as THREE.BufferAttribute
      writeFrameUvs(posAttr.array as Float32Array, base, count, frame, uvAttr.array as Float32Array)
      uvAttr.needsUpdate = true
      return
    }

    // Definition-member path: the shared per-member cache backs every batch
    // slot AND every materialized instance's face geometry with the SAME
    // underlying Float32Array, so one write covers them all — only the
    // THREE.BufferAttribute wrapper objects need their `needsUpdate` flagged.
    const variants = this.memberGeometryCache.get(objectId)
    if (variants === undefined) return
    // Every inherited variant has its own arrays; the positions are the same.
    for (const cached of variants.values()) {
      writeFrameUvs(cached.positions, base, count, frame, cached.uvs)
    }
    for (const batch of this.batches.values()) {
      if (batch.memberId !== objectId) continue
      const attr = batch.mesh.geometry.getAttribute('uv') as THREE.BufferAttribute | undefined
      if (attr !== undefined) attr.needsUpdate = true
    }
    for (const g of this.instanceGroups.values()) {
      // A nested definition can place the same member more than once — patch
      // EVERY matching placement's face mesh, not just the first.
      g.memberIds.forEach((mid, idx) => {
        if (mid !== objectId) return
        const attr = g.facesMeshes[idx].geometry.getAttribute('uv') as THREE.BufferAttribute | undefined
        if (attr !== undefined) attr.needsUpdate = true
      })
    }
  }

  private _clearSketchLines(): void {
    if (this.sketchLines !== null) {
      this.fatLines.disposeSegments(this.sketchLines)
      this.sketchGroup.remove(this.sketchLines)
      this.sketchLines = null
    }
    if (this.sketchLinesAttached !== null) {
      this.fatLines.disposeSegments(this.sketchLinesAttached)
      this.sketchGroup.remove(this.sketchLinesAttached)
      this.sketchLinesAttached = null
    }
    if (this.sketchLinesPlain !== null) {
      this.fatLines.disposeSegments(this.sketchLinesPlain)
      this.sketchGroup.remove(this.sketchLinesPlain)
      this.sketchLinesPlain = null
    }
  }

  private _clearSketchRegions(): void {
    for (const mesh of this.sketchRegionMeshes.values()) {
      mesh.geometry.dispose()
      ;(mesh.material as THREE.Material).dispose()
      this.sketchGroup.remove(mesh)
    }
    this.sketchRegionMeshes.clear()
  }

  /** Dispose all GPU resources */
  dispose(): void {
    this.hover = null
    this._clearHoverHighlight()
    this._clearSectionCut()
    if (this.sketchHighlight !== null) {
      this.fatLines.disposeSegments(this.sketchHighlight)
      this.sketchGroup.remove(this.sketchHighlight)
      this.sketchHighlight = null
    }
    if (this.imprintHighlight !== null) {
      this.fatLines.disposeSegments(this.imprintHighlight)
      this.sketchGroup.remove(this.imprintHighlight)
      this.imprintHighlight = null
    }
    this.scene.onBeforeRender = () => {}
    this.worldBatches.dispose()
    for (const id of [...this.objectGroups.keys()]) {
      this._removeObjectGroup(id)
    }
    for (const id of [...this.instanceGroups.keys()]) {
      this._disposeMaterializedGroup(id)
    }
    this._disposeAllBatches()
    this.instanceRecords.clear()
    this.previewMaterialized.clear()
    this.memberGeometryCache.clear()
    // Dispose and revoke cached textures.
    for (const tex of this.textureCache.values()) {
      tex.dispose()
    }
    this.textureCache.clear()
    this.setHealthOverlay(null)
    this._clearSketchLines()
    this._clearSketchRegions()
    this._clearDefDrawing()
    this._clearGuides()
    this._clearAnnotationLines()
    for (const billboard of this.annotationBillboards.values()) {
      billboard.dispose()
    }
    this.annotationBillboards.clear()
    this.annotationBase.clear()
    this.annotationFlipState.clear()
    this._disposeSectionWidget()
    this.sectionClipPlane = null
  }
}
