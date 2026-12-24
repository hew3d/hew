/**
 * inferenceColor — the single source of truth for the CSS color of an
 * inference/snap by kind. Shared by the `InferenceTooltip` chip border and the
 * `SnapDot` marker so the two overlays never disagree on a color (Refinement
 * pass, issue B). Mirrors `CueLayer.ts`'s three.js `SNAP_COLORS` values; kept
 * separate because one is a DOM/CSS concern and the other a three.js material
 * concern.
 */
import { axisColorForDirection } from './axisColors'
import type { InferenceInfo } from './Viewport'
import { WORLD_DRAWING_AXES } from '../tools/drawingAxes'

/** CSS hex per snap kind. */
export const KIND_CSS_COLOR: Record<string, string> = {
  endpoint: '#00cc44',
  center: '#00aa88',
  quadrant: '#00aa88',
  tangent: '#b050d0',
  midpoint: '#00cccc',
  intersection: '#ffaa00',
  'on-edge': '#cc2200',
  'on-intersection-line': '#e05a00',
  'on-face': '#0055cc',
  'on-guide': '#9933cc',
  ground: '#888888',
  plane: '#888888',
  parallel: '#d02ad0',
  perpendicular: '#d02ad0',
}

/** Generous tolerance — a label/color decision, not a snap decision (the
 * kernel already decided the snap; we're just naming the axis for display when
 * the direction happens to be axis-aligned). */
const AXIS_LABEL_TOL_DOT = Math.cos((10 * Math.PI) / 180)
const AXIS_NAME = ['red', 'green', 'blue'] as const

/** The axis name ('red'|'green'|'blue') for an inference whose direction is
 * (near) axis-aligned WITH the CURRENT drawing-axes frame (tool-parity §4 —
 * `info.frame`, defaulting to world identity when the caller didn't attach
 * one), else null. */
export function inferenceAxisName(info: InferenceInfo): (typeof AXIS_NAME)[number] | null {
  if (info.direction === undefined) return null
  const match = axisColorForDirection(info.direction, AXIS_LABEL_TOL_DOT, undefined, info.frame ?? WORLD_DRAWING_AXES)
  return match !== null ? AXIS_NAME[match.axis] : null
}

/** The CSS color string for an inference — an `--axis-*` var when it's an
 * axis snap (or LineTool's from-point closing inference, which rides an
 * axis exactly the same way), otherwise the kind's hex (falling back to
 * `--text-faint`). */
export function inferenceCssColor(info: InferenceInfo): string {
  const axisName = inferenceAxisName(info)
  if ((info.kind === 'on-axis' || info.kind === 'from-point') && axisName !== null) {
    return `var(--axis-${axisName})`
  }
  return KIND_CSS_COLOR[info.kind] ?? 'var(--text-faint)'
}

/** The CSS color of a drawing-plane pip (view-die design §3.1, §4): the
 *  `--axis-*` token for red, green and blue, the `--plane-custom` violet
 *  otherwise. */
export function planePipCssColor(pip: 'red' | 'green' | 'blue' | 'custom'): string {
  // oxlint-disable-next-line lingui/no-unlocalized-strings -- CSS values
  return pip === 'custom' ? 'var(--plane-custom, #c77dff)' : `var(--axis-${pip})`
}
