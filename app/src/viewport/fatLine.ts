/**
 * fatLine — shared helper for screen-space-thick lines (Refinement pass).
 *
 * WebGL renders every `THREE.Line`/`LineSegments` at 1px regardless of
 * `linewidth`, so tool previews (rubber-band rectangles/circles/polylines) and
 * committed sketch edges were nearly invisible ("no well-defined lines showing
 * the outline"). This wraps three's `LineSegments2`/`LineMaterial` (the fat-line
 * examples module) so those overlays get a real, readable pixel width — the same
 * technique the origin axes use.
 *
 * `LineMaterial` needs its `resolution` uniform kept at the canvas pixel size or
 * the width is wrong; `updateFatLineResolutions` (called on resize/DPR change —
 * see Viewport's `ResizeObserver`) handles that, and new lines are born at the
 * last known resolution so they're correct on their very first frame.
 *
 * `updateFatLineResolutions` used to `scene.traverse()` every `Object3D` each
 * rendered frame to find the handful of `LineSegments2` materials that needed
 * it — on a large document (thousands of object/instance nodes) that walk was
 * measurable per-orbit-frame overhead just to set a uniform on a few dozen
 * materials at most. Instead every fat-line material is registered here at
 * construction (`makeFatSegments`) and dropped at disposal
 * (`disposeFatSegments`), so the update is O(live fat lines) and only runs
 * when the canvas size actually changes.
 */
import * as THREE from 'three'
import { LineSegments2 } from 'three/examples/jsm/lines/LineSegments2.js'
import { LineSegmentsGeometry } from 'three/examples/jsm/lines/LineSegmentsGeometry.js'
import { LineMaterial } from 'three/examples/jsm/lines/LineMaterial.js'
import { DEPTH_BIAS } from './depthPolicy'

/** Shared style for draw-tool rubber-band previews: a bright, readable blue
 * that reads on both the dark and light ground. Depth-tested (a rubber-band
 * hides behind nearer geometry like any linework), with the PREVIEW depth
 * bias so a band running along committed sketch lines, object edges, or the
 * ground plane resolves ties deterministically instead of by a world-space
 * z-lift (see depthPolicy.ts — previews used to float +1mm off the ground). */
export const PREVIEW_LINE_STYLE = {
  color: 0x4d90ff,
  widthPx: 2.5,
  depthTest: true,
  renderOrder: 997,
  depthBias: DEPTH_BIAS.PREVIEW,
} as const

export interface FatSegmentsOpts {
  color: number
  /** Screen width in px. */
  widthPx: number
  dashed?: boolean
  opacity?: number
  depthTest?: boolean
  renderOrder?: number
  dashSize?: number
  gapSize?: number
  /** Force `transparent` (e.g. for a material whose opacity is animated later,
   * like the sketch-isolation fade). Defaults to true when opacity<1 or dashed. */
  transparent?: boolean
  /**
   * Rung on the depth-bias ladder (`DEPTH_BIAS` in depthPolicy.ts), applied
   * as `polygonOffset` factor *and* units. Fat lines rasterize as triangle
   * strips, so unlike native `GL_LINES` they can be depth-biased — this is
   * how coincident linework (a sketch line over an object edge, a preview
   * over a sketch line) resolves depth ties deterministically instead of
   * shimmering on every repaint. Omitted → no offset (bias 0, the native-line
   * reference level).
   */
  depthBias?: number
  /**
   * The width is already in DEVICE pixels of a specific render (a print
   * pass's edge overlay) — `setFatLineWidthScale` leaves it alone.
   */
  absoluteWidth?: boolean
}

/**
 * The state fat lines share: the registry of live fat-line materials, the
 * last canvas size (new lines are born at it), and the print pass's width
 * scale. One context belongs to one canvas; two canvases alive at once each
 * need their own (see D16).
 */
export interface FatLineContext {
  /** Build a fat `LineSegments2` in this context (registered for resize and
   * width-scale updates). */
  makeSegments(positions: ArrayLike<number>, opts: FatSegmentsOpts): LineSegments2
  /** Dispose a line built in this context and drop it from the registry. */
  disposeSegments(obj: THREE.Object3D): void
  /** A fat-line material of this context on its own, for a caller that
   * supplies its own geometry (registered like a line's). */
  makeMaterial(opts: FatSegmentsOpts): LineMaterial
  /** Dispose a `makeMaterial` material and drop it from the registry. */
  disposeMaterial(material: LineMaterial): void
  /** Point every registered material in this context at a canvas pixel size. */
  updateResolutions(width: number, height: number): void
  /** The last size handed to `updateResolutions`. */
  getResolution(): { width: number; height: number }
  /** Scale every registered width in this context relative to its creation
   * width (skipping `absoluteWidth` lines). Factor 1 restores exactly. */
  setWidthScale(factor: number): void
}

/** A fresh, independent fat-line context. */
export function createFatLineContext(): FatLineContext {
  /** Last canvas size seen, so freshly-built lines start at the right width. */
  const lastRes = new THREE.Vector2(1, 1)

  /**
   * Every live fat-line material, keyed by the material itself. Populated by
   * `makeSegments`, cleared by `disposeSegments` — callers that build a
   * `LineSegments2` any other way won't get resolution updates (there are none
   * in this codebase; `makeSegments` is the sole constructor).
   */
  const registry = new Set<LineMaterial>()

  const makeMaterial = (opts: FatSegmentsOpts): LineMaterial => {
    const mat = new LineMaterial({
      color: opts.color,
      linewidth: opts.widthPx,
      dashed: opts.dashed ?? false,
      dashSize: opts.dashSize ?? 0.2,
      gapSize: opts.gapSize ?? 0.15,
      transparent: opts.transparent ?? ((opts.opacity ?? 1) < 1 || (opts.dashed ?? false)),
      opacity: opts.opacity ?? 1,
      depthTest: opts.depthTest ?? true,
      polygonOffset: opts.depthBias !== undefined,
      polygonOffsetFactor: opts.depthBias ?? 0,
      polygonOffsetUnits: opts.depthBias ?? 0,
    })
    mat.resolution.copy(lastRes)
    registry.add(mat)
    if (opts.absoluteWidth === true) mat.userData.absoluteWidth = true
    return mat
  }

  const disposeMaterial = (mat: LineMaterial): void => {
    registry.delete(mat)
    mat.dispose()
  }

  return {
    makeMaterial,
    disposeMaterial,

    makeSegments(positions, opts) {
      const geo = new LineSegmentsGeometry()
      geo.setPositions(positions instanceof Float32Array ? positions : new Float32Array(positions))
      const mat = makeMaterial(opts)
      const line = new LineSegments2(geo, mat)
      if (opts.dashed ?? false) line.computeLineDistances()
      if (opts.renderOrder !== undefined) line.renderOrder = opts.renderOrder
      return line
    },

    disposeSegments(obj) {
      if (obj instanceof LineSegments2) {
        obj.geometry.dispose()
        disposeMaterial(obj.material as LineMaterial)
      }
    },

    updateResolutions(width, height) {
      lastRes.set(width, height)
      for (const mat of registry) {
        mat.resolution.set(width, height)
      }
    },

    getResolution() {
      return { width: lastRes.x, height: lastRes.y }
    },

    setWidthScale(factor) {
      for (const mat of registry) {
        if (mat.userData.absoluteWidth === true) continue
        let base = mat.userData.baseLinewidth as number | undefined
        if (base === undefined) {
          base = mat.linewidth
          mat.userData.baseLinewidth = base
        }
        mat.linewidth = base * factor
      }
    },
  }
}

/** The context the main viewport uses; the free functions below act on it. */
export const defaultFatLineContext: FatLineContext = createFatLineContext()

/**
 * Build a fat `LineSegments2` from flat segment-pair positions
 * (`[ax,ay,az, bx,by,bz, …]` — the same layout the tools already produce for
 * `THREE.LineSegments`), in the default context.
 */
export function makeFatSegments(positions: ArrayLike<number>, opts: FatSegmentsOpts): LineSegments2 {
  return defaultFatLineContext.makeSegments(positions, opts)
}

/** Dispose a fat line's geometry + material, and drop it from the default
 * context's resolution registry. */
export function disposeFatSegments(obj: THREE.Object3D): void {
  defaultFatLineContext.disposeSegments(obj)
}

/**
 * Point every default-context fat-line material at the current canvas pixel
 * size — required for correct fat-line width. Call only when the canvas
 * resolution changes (mount, resize, DPR change) — NOT every render frame.
 */
export function updateFatLineResolutions(width: number, height: number): void {
  defaultFatLineContext.updateResolutions(width, height)
}

/** The last canvas size handed to `updateFatLineResolutions` — a print pass
 * reads it to restore after rendering at page resolution. */
export function getFatLineResolution(): { width: number; height: number } {
  return defaultFatLineContext.getResolution()
}

/**
 * Multiply every default-context fat-line width by `factor` (relative to the
 * width it was CREATED with — calling this twice does not compound), skipping
 * materials built with `absoluteWidth`. A print pass renders at 300 dpi and
 * wants sketch/annotation/preview lines to keep their physical size, so it
 * scales by dpi/96 for the pass and back to 1 afterwards. Factor 1 restores
 * exactly.
 */
export function setFatLineWidthScale(factor: number): void {
  defaultFatLineContext.setWidthScale(factor)
}
