/* oxlint-disable lingui/no-unlocalized-strings -- True Curves strings are not yet wrapped for translation: this file is English-only until they are */
/** Pure helpers shared by the Fillet stages. */

import { formatLengthIn, formatLengthLimit, getLengthUnit } from '../../settings/units'
import { SOURCE_LOCALE } from '../../i18n/locales'
import { parseLengthWith } from '../../units/lengthParse'
import type { V3 as GeoV3 } from '../../viewport/geoHelpers'
import type { Ray } from '../../viewport/math'
import { type CurveToken } from '../curveInput'
import { getFilletSettings, type FilletProfile } from '../filletSettings'
import { type V3 } from '../filletMath'
import { type Corner2d } from '../filletCorner2d'
import { type CornerTarget } from '../filletPick'
import type { Pick, Sized, Resolved } from './types'
import { effectiveDecimalMark } from '../../settings/decimalMark'
import { valueListSeparator } from '../../units/decimalText'

/** A size's primary length, as the kernel's `BlendProfile::size` reads it
 *  (a chamfer's first setback); a bullnose has none. */
export function sizeOf(s: Sized): number | null {
  switch (s.kind) {
    case 'round':
    case 'cove':
      return s.radius
    case 'chamfer':
      return s.a
    case 'shape':
      return s.width
    case 'bullnose':
      return null
  }
}

/** `s` scaled by `f`, as `BlendProfile::scaled` scales (a chamfer's two
 *  setbacks by one factor). */
export function scaledSized(s: Sized, f: number): Sized {
  switch (s.kind) {
    case 'round':
    case 'cove':
      return { ...s, radius: s.radius * f }
    case 'chamfer':
      return { ...s, a: s.a * f, b: s.b * f }
    case 'shape':
      return { ...s, width: s.width * f }
    case 'bullnose':
      return s
  }
}

/** Drawn corners take only Round and Chamfer (`armCorner`). */
export function cornerProfileOk(): boolean {
  const kind = getFilletSettings().profile.kind
  return kind === 'round' || kind === 'chamfer'
}

export function isDigitStart(key: string): boolean {
  return (key >= '0' && key <= '9') || key === '.' || key === ',' || key === '-'
}

/** Whether `b` is the pointer ray `a` again. The Viewport replays the
 *  pointer's ray after a key, and a ray rebuilt from the camera can differ
 *  in its last bits; any real move is many orders larger. */
export function replaysRay(a: Ray | null, b: Ray): boolean {
  if (a === null) return false
  const close = (x: number, y: number): boolean => Math.abs(x - y) <= 1e-9 * Math.max(1, Math.abs(x))
  return a.origin.every((v, i) => close(v, b.origin[i])) && a.direction.every((v, i) => close(v, b.direction[i]))
}

export function offsetBy(p: V3, dir: V3, d: number): V3 {
  return [p[0] + dir[0] * d, p[1] + dir[1] * d, p[2] + dir[2] * d]
}

export function cornerGeomOf(c: CornerTarget): Corner2d {
  return { c: c.point as GeoV3, p: c.p as GeoV3, q: c.q as GeoV3 }
}

/** The edge of a pick's chain nearest its picked point. */
export function nearestEdge(p: Pick): bigint | null {
  const seg = p.chain.segments
  let best: { d: number; i: number } | null = null
  for (let i = 0; i < p.chain.edges.length; i++) {
    const a: V3 = [seg[i * 6], seg[i * 6 + 1], seg[i * 6 + 2]]
    const b: V3 = [seg[i * 6 + 3], seg[i * 6 + 4], seg[i * 6 + 5]]
    const ab: V3 = [b[0] - a[0], b[1] - a[1], b[2] - a[2]]
    const l2 = ab[0] * ab[0] + ab[1] * ab[1] + ab[2] * ab[2]
    const t = l2 > 0 ? Math.max(0, Math.min(1, ((p.point[0] - a[0]) * ab[0] + (p.point[1] - a[1]) * ab[1] + (p.point[2] - a[2]) * ab[2]) / l2)) : 0
    const d = Math.hypot(a[0] + ab[0] * t - p.point[0], a[1] + ab[1] * t - p.point[1], a[2] + ab[2] * t - p.point[2])
    if (best === null || d < best.d) best = { d, i }
  }
  return best === null ? (p.chain.edges[0] ?? null) : p.chain.edges[best.i]
}

/** The token a successful size repeats as (a double-click, the next retype). */
export function tokenOf(r: Resolved): CurveToken | null {
  const s = r.sized
  switch (s.kind) {
    case 'round':
    case 'cove':
      return { kind: 'length', meters: s.radius }
    case 'chamfer':
      return s.asymmetric ? { kind: 'pair', a: s.a, b: s.b } : { kind: 'length', meters: s.a }
    case 'shape':
      return { kind: 'length', meters: s.width }
    default:
      return null
  }
}

/** A size spelled with every digit it has (the Exact precision of the
 *  current unit): a label naming a size to be made must not round it. */
export function formatSize(meters: number): string {
  return formatLengthIn(meters, getLengthUnit(), 'exact')
}

/** The size of a blend as built, for a status note: spelled as `formatSize`
 *  does unless that reads larger than the size (one built at a limit sits a
 *  hair under a round number) or leaves the fractions of an inch for
 *  decimals. Then it is spelled as the limit was. */
export function formatBuiltSize(meters: number): string {
  const exact = formatSize(meters)
  const unit = getLengthUnit()
  const decimals = (unit === 'frac_in' || unit === 'arch') && /\d[.,]\d/.test(exact)
  // A label, not a typed buffer: either mark reads.
  const read = parseLengthWith(exact, unit, SOURCE_LOCALE)
  return !decimals && read !== null && read <= meters + 1e-12 ? exact : formatLengthLimit(meters)
}

/** What `profile` takes of the token `t` when it repeats it: only a chamfer
 *  takes two distances, any other profile the first. */
export function repeatToken(t: CurveToken, profile: FilletProfile): CurveToken {
  return t.kind === 'pair' && profile.kind !== 'chamfer' ? { kind: 'length', meters: t.a } : t
}

export function tokenText(t: CurveToken): string {
  switch (t.kind) {
    case 'length':
      return formatSize(t.meters)
    case 'pair':
      return `${formatSize(t.a)}${valueListSeparator(effectiveDecimalMark())} ${formatSize(t.b)}`
    default:
      return ''
  }
}
