/**
 * The window's render mode as the tools' own picking helpers see it.
 *
 * The kernel applies the mode's face policy to every snap and face pick
 * (`Scene.set_render_mode`); a few app-side helpers decide things the kernel
 * cannot (`FacePickCache.faceThrough`'s hidden-point fallback is for X-ray
 * only — Wireframe has no faces to adopt). They read the mode here, set by
 * the Viewport alongside the kernel switch.
 *
 * `pickPolicyGeneration` moves on every change, so a pick memoized for a ray
 * before the switch (the per-event `FacePickCache` / `SketchPickCache`, keyed
 * by the Ray object a held pointer's re-resolve reuses) is never served
 * after it. It moves on a change to the editing scope or to the model too:
 * a memoized pick holds handles, and a commit, Undo or retype can retire
 * them while the same ray is still in use.
 *
 * The pick aperture (`setPickAperture`) is the camera's projection as the
 * same helpers need it: `FacePickCache.faceThrough`'s boundary ring and lean
 * dead zone are a pixel and a half wide on screen under either projection
 * (`pickNudgeRad`).
 */
import type { RenderMode } from '../viewport/SceneRenderer'
import type { ApertureBasis } from '../viewport/math'
import { apertureForPixelRadius } from '../viewport/math'

/** Angular nudge of the boundary probes in `FacePickCache.faceThrough`
 *  under perspective — about a pixel and a half of a 45° view on a 720 px
 *  canvas, so a probe lands on the face beside an edge without reaching
 *  anything a hand would not have aimed at. Also the lean dead zone
 *  (view-plane design §4.2): a cursor closer than this to the snapped point
 *  gives no reading of which way it leans. Parallel projection derives the
 *  same on-screen width from `PICK_NUDGE_PX` (`pickNudgeRad`). */
export const PICK_NUDGE_RAD = 0.002
/** The boundary ring's radius and the lean dead zone in screen pixels —
 *  what `PICK_NUDGE_RAD` spans under perspective, and what `pickNudgeRad`
 *  converts to an angle at the snapped point's distance under parallel
 *  projection, where a fixed angle would be a different number of pixels at
 *  every depth. */
export const PICK_NUDGE_PX = 1.5

let mode: RenderMode = 'shaded'
let generation = 0

/** Record the window's render mode (the Viewport calls this when it pushes
 *  the mode to the kernel). A change starts a new pick generation. */
export function setPickRenderMode(next: RenderMode): void {
  if (next === mode) return
  mode = next
  generation += 1
}

/** The render mode the tools' picks follow. */
export function pickRenderMode(): RenderMode {
  return mode
}

/** A counter that moves whenever the render mode, the editing scope or the
 *  model does: memoized picks keyed to an older value are stale. */
export function pickPolicyGeneration(): number {
  return generation
}

/** The editing scope changed (`pushPickScope`): memoized picks keyed to an
 *  older generation are stale even though no pointer moved and the render
 *  mode is unchanged. */
export function bumpPickScopeGeneration(): void {
  generation += 1
}

/** The model changed (the renderer is re-reading it): memoized picks may
 *  name faces and sketches that are gone, though no pointer moved. */
export function bumpPickDocumentGeneration(): void {
  generation += 1
}

let aperture: { basis: ApertureBasis; viewportHeightPx: number } = {
  basis: { kind: 'perspective', fovYDeg: 45 },
  viewportHeightPx: 720,
}

/** Record the camera's pick aperture (the Viewport calls this wherever it
 *  builds an `ApertureBasis`, and once per frame). Until the first call the
 *  aperture is a perspective one, so a caller that never sets it keeps the
 *  perspective constant. */
export function setPickAperture(basis: ApertureBasis, viewportHeightPx: number): void {
  aperture = { basis, viewportHeightPx }
}

/**
 * The boundary ring's angular radius, and the lean dead zone, for a ray to a
 * point `distanceToPoint` meters from the eye: `PICK_NUDGE_PX` on screen in
 * either projection. Perspective is the constant `PICK_NUDGE_RAD` (about
 * 1.5 px of a 45° view on a 720 px canvas), whatever the distance. Under
 * parallel projection a pixel is a fixed world width, so the angle that
 * spans it at the point shrinks with distance: `PICK_NUDGE_PX` world-per-
 * pixel widths over the distance (floored, so a point at the eye stays
 * finite).
 */
export function pickNudgeRad(distanceToPoint: number): number {
  if (aperture.basis.kind === 'perspective') return PICK_NUDGE_RAD
  const radius = apertureForPixelRadius(aperture.basis, PICK_NUDGE_PX, aperture.viewportHeightPx)
  return radius / Math.max(distanceToPoint, 1e-6)
}

/** Screen reach (pixels) of a sketch pick — the same radius a drawn line's
 *  click uses (`DRAFT_PICK_PX` in `snapSelection.ts`). */
export const SKETCH_PICK_PX = 8

/**
 * The world radius to pass as the trailing `world_radius` argument of the
 * kernel's sketch picks (`pick_sketch`, `pick_sketch_edge`,
 * `pick_sketch_vertex`, `pick_sketch_edge_in_instance`,
 * `pick_instance_sketch_edge`). Under parallel projection the kernel's
 * angular cone shrinks to nothing at the near plane and its reach does not
 * follow zoom, so the pick is a cylinder of `SKETCH_PICK_PX` screen pixels.
 * Under perspective (or before the camera is known) it is undefined and the
 * kernel keeps its cone.
 */
export function sketchPickRadius(): number | undefined {
  if (aperture.basis.kind !== 'parallel') return undefined
  const r = apertureForPixelRadius(aperture.basis, SKETCH_PICK_PX, aperture.viewportHeightPx)
  return r > 0 && Number.isFinite(r) ? r : undefined
}
