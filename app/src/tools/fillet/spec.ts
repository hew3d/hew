/* oxlint-disable lingui/no-unlocalized-strings -- True Curves strings are not yet wrapped for translation: this file is English-only until they are */
/** Pure size and kernel-spec arithmetic for the Fillet tool: an amount into a size, a size into the kernel BlendSpec JSON, and the drawn-corner limits. No state. */

import { formatLengthLimit, getLengthUnit } from '../../settings/units'
import { arcSegments, segmentsPerTurn } from '../arcMath'
import { parseCurveInput } from '../curveInput'
import { getFilletSettings, type FilletProfile } from '../filletSettings'
import { MIN_FILLET_SIZE, chamferFromAngle, clampBlendSegments, customArcSegments, roundRadiusFromSetback, type ProfileShapeJson } from '../filletMath'
import { cornerMaxSetback, cornerRadiusFromSetback } from '../filletCorner2d'
import { gripStateIsActive, handlesForSpec, type GripState } from '../filletGrips'
import type { Amount, SolidTarget, CornerArm, ArmTarget, Pick, Sized, Resolved, ArmedStage, EditStage } from './types'
import { sizeOf, scaledSized } from './helpers'
import { effectiveDecimalMark } from '../../settings/decimalMark'
import { valueListSeparator } from '../../units/decimalText'
import { t } from '@lingui/core/macro'

/** Turns an amount into a size for the profile, or says why not. */
export function resolve(primary: ArmTarget, amountIn: Amount, profile: FilletProfile): Resolved | { error: string } {
  // The handle names the headline size directly, as a typed length does;
  // an uneven chamfer being repeated names both of its distances.
  const amount: Amount =
    amountIn.src !== 'handle'
      ? amountIn
      : {
          src: 'typed',
          token:
            amountIn.repeat?.kind === 'pair' && profile.kind === 'chamfer'
              ? amountIn.repeat
              : { kind: 'length', meters: amountIn.size },
        }
  const theta = primary.kind === 'solid' ? primary.anchor.theta : primary.theta
  const typed = amount.src === 'typed' ? amount.token : null
  if (typed !== null && typed.kind !== 'length' && typed.kind !== 'pair' && typed.kind !== 'lengthAngle') {
    const pair = `6${valueListSeparator(effectiveDecimalMark())}3`
    return { error: t`Type a size, like 6, or two sizes, like ${pair} for a chamfer.` }
  }
  switch (profile.kind) {
    case 'round':
    case 'cove': {
      let r: number
      if (amount.src === 'pointer') {
        r = profile.kind === 'round' ? roundRadiusFromSetback(amount.d, theta) : amount.d
      } else if (typed !== null && typed.kind === 'length') {
        r = typed.meters
      } else {
        return { error: 'Type one length for a fillet, like 6.' }
      }
      return { sized: { kind: profile.kind, radius: r }, headline: r, label: 'Radius' }
    }
    case 'chamfer': {
      if (amount.src === 'pointer') {
        return { sized: { kind: 'chamfer', a: amount.d, b: amount.d, asymmetric: false }, headline: amount.d, label: 'Distance' }
      }
      if (typed !== null && typed.kind === 'length') {
        return { sized: { kind: 'chamfer', a: typed.meters, b: typed.meters, asymmetric: false }, headline: typed.meters, label: 'Distance' }
      }
      if (typed !== null && typed.kind === 'pair') {
        return { sized: { kind: 'chamfer', a: typed.a, b: typed.b, asymmetric: true }, headline: typed.a, label: 'Distance' }
      }
      if (typed !== null && typed.kind === 'lengthAngle') {
        const r = chamferFromAngle(typed.meters, typed.radians, theta)
        if (!r.ok) return { error: "That angle doesn't fit this edge." }
        return { sized: { kind: 'chamfer', a: typed.meters, b: r.setbackB, asymmetric: true }, headline: typed.meters, label: 'Distance' }
      }
      return { error: 'Type a distance.' }
    }
    case 'bullnose':
      return { sized: { kind: 'bullnose' }, headline: null, label: 'Radius' }
    case 'shape': {
      const shape = profile.shape as ProfileShapeJson
      let width: number
      if (amount.src === 'pointer') width = amount.side === 'A' ? amount.d : amount.d / shape.b
      else if (typed !== null && typed.kind === 'length') width = typed.meters
      else return { error: 'Type one width.' }
      return { sized: { kind: 'shape', width }, headline: width, label: 'Width' }
    }
  }
}

/** A kernel size limit, in world units, and what sets it. */
export interface Fit {
  max: number
  limitedBy: string
}

/** `sized` brought down to the primary size `max`, both distances of a
 *  chamfer by one factor. The primary size is `max` exactly, so a rounding
 *  error cannot put it back past the limit. */
export function sizedAt(sized: Sized, max: number): Sized {
  const size = sizeOf(sized)
  if (size === null) return sized
  const s = scaledSized(sized, max / size)
  switch (s.kind) {
    case 'round':
    case 'cove':
      return { ...s, radius: max }
    case 'chamfer':
      return { ...s, a: max }
    case 'shape':
      return { ...s, width: max }
    case 'bullnose':
      return s
  }
}

/** The size to try after `asked` was refused with the limit `max`, or null
 *  when the limit gives nothing smaller to try. A limit that is the asked
 *  size to the last bits steps a hair inside it. */
export function sizeToTry(asked: number, max: number): number | null {
  if (!(max > MIN_FILLET_SIZE) || max > asked * (1 + 1e-9)) return null
  return max < asked * (1 - 1e-12) ? max : asked * (1 - 1e-9)
}

/** "Fits up to 99.9 mm here. Made a 99.9 mm round.": the status note after a
 *  size too large to build was made at the limit instead. */
export function fittedNote(fit: Fit, sized: Sized): string {
  const size =
    sized.kind === 'chamfer' && sized.asymmetric
      ? `${formatLengthLimit(sized.a)}${valueListSeparator(effectiveDecimalMark())} ${formatLengthLimit(sized.b)}`
      : formatLengthLimit(sizeOf(sized) ?? fit.max)
  const noun = sized.kind === 'shape' ? 'profile' : sized.kind
  const article = /^(8|(11|18)(?!\d))/.test(size) ? 'an' : 'a'
  // A size the kernel knows fits but could not show to be the largest.
  if (fit.limitedBy === 'known_fit') return `Made ${article} ${size} ${noun}, a size that fits here.`
  return `Fits up to ${formatLengthLimit(fit.max)} here. Made ${article} ${size} ${noun}.`
}

/** The facet count a blend spec's profile names; '' for one without. */
export function facetsOf(spec: string): number | '' {
  const { profile } = JSON.parse(spec) as { profile: { segments?: number; arc_segments?: number } }
  return profile.segments ?? profile.arc_segments ?? ''
}

/** What a size limit depends on besides the size: the profile and its
 *  proportions, the corners, the facet count override. */
export function limitKey(t: SolidTarget, sized: Sized, profile: FilletProfile): string {
  const settings = getFilletSettings()
  const ratio = sized.kind === 'chamfer' ? `${sized.b / sized.a}` : ''
  const side = String(sideOf(t, sized) ?? '')
  const shape = profile.kind === 'shape' ? profile.id : ''
  return [sized.kind, ratio, side, shape, settings.corners, settings.segmentsOverride ?? ''].join('|')
}

/** The spec's `pick`: what the person picked, which the kernel records and
 *  starts from again when a neighboring blend changes. `follow` edges are
 *  followed along their smooth runs; `exact` ones are taken as they are. */
export interface BlendPick {
  follow?: string[]
  exact?: string[]
}

/** The `pick` of `picks`: an exact pick's chain as `exact`; any other's seeds
 *  as `follow`, or its chain where it has none or is a face pick (a face
 *  made of facets has loop edges that no seed's run reaches). Each list is
 *  left out when empty, and the whole where both are. */
export function blendPickOf(picks: readonly Pick[]): BlendPick | undefined {
  const follow = new Set<string>()
  const exact = new Set<string>()
  for (const p of picks) {
    if (p.exact) for (const e of p.chain.edges) exact.add(String(e))
    else for (const e of p.face || p.seeds.length === 0 ? p.chain.edges : p.seeds) follow.add(String(e))
  }
  if (follow.size === 0 && exact.size === 0) return undefined
  return { ...(follow.size > 0 ? { follow: [...follow] } : {}), ...(exact.size > 0 ? { exact: [...exact] } : {}) }
}

/** What a blend spec reads of its target. */
export interface SpecTarget {
  edges: readonly bigint[]
  /** The picks behind `edges`; a `SolidTarget` and every view of it has
   *  them. */
  picks?: readonly Pick[]
  frame: { scale: number }
  primaryFace: bigint | null
  anchor: { theta: number; faceA: bigint }
}

/** The side a spec names for `sized`: the face under the pointer at the
 *  pick, for a profile whose two sides differ. Null names none, and the
 *  kernel decides. */
function sideOf(t: SpecTarget, sized: Sized): bigint | null {
  const sided = sized.kind === 'shape' || (sized.kind === 'chamfer' && sized.asymmetric)
  return sided ? t.primaryFace : null
}

/** The kernel `BlendSpec` JSON for `target` at `sized`, with the size
 *  multiplied by `k` (1/scale for a preview inside an instance) and the
 *  grips converted to the same units. The automatic facet count follows
 *  `facetsFor` (default `sized`): a preview held at the size limit keeps
 *  the asked size's count, as the kernel's own clamped preview does. */
export function specJson(
  target: SpecTarget,
  sized: Sized,
  profile: FilletProfile,
  k: number,
  grips: GripState | null,
  facetsFor: Sized = sized,
  handleScale = 1,
): string {
  const settings = getFilletSettings()
  const theta = target.anchor.theta
  const seg = (r: number): number =>
    clampBlendSegments(settings.segmentsOverride ?? arcSegments(r, Math.PI - theta))
  const facetSize = sizeOf(facetsFor) ?? 0
  const primary = sideOf(target, sized)
  let profileJson: Record<string, unknown>
  switch (sized.kind) {
    case 'round':
      profileJson = { kind: 'round', radius: sized.radius * k, segments: seg(facetSize) }
      break
    case 'cove':
      profileJson = { kind: 'cove', radius: sized.radius * k, segments: seg(facetSize) }
      break
    case 'chamfer':
      profileJson = { kind: 'chamfer', setback_a: sized.a * k, setback_b: sized.b * k }
      break
    case 'bullnose':
      profileJson = { kind: 'bullnose', segments: clampBlendSegments(settings.segmentsOverride ?? 12) }
      break
    case 'shape': {
      const shape = (profile as Extract<FilletProfile, { kind: 'shape' }>).shape as ProfileShapeJson
      profileJson = {
        kind: 'custom',
        shape,
        width: sized.width * k,
        arc_segments: clampBlendSegments(
          settings.segmentsOverride ?? customArcSegments(shape, facetSize, segmentsPerTurn),
        ),
      }
      break
    }
  }
  const spec: Record<string, unknown> = {
    edges: target.edges.map(String),
    profile: profileJson,
    corners: settings.corners,
  }
  if (primary !== null) spec.primary = String(primary)
  const pick = blendPickOf(target.picks ?? [])
  if (pick !== undefined) spec.pick = pick
  if (grips !== null && gripStateIsActive(grips)) {
    // Grips are kept in the object's own frame, the sizes in world units:
    // `k` turns world units into the call's, so object units take
    // `k * scale` (1 for a preview on the definition object; the scale for
    // a commit through an instance, which divides every length by it).
    const g = k * target.frame.scale
    if (grips.stops.start > 0 || grips.stops.end > 0) {
      spec.stops = { start: grips.stops.start * g, end: grips.stops.end * g }
    }
    // Handle radii scale with a clamped size as the kernel's
    // `BlendSpec::at_size` scales them, so a held or committed size is the
    // shape the clamped preview showed.
    const handles = handlesForSpec(grips)
    if (handles !== undefined) spec.handles = handles.map((h) => ({ ...h, at: h.at * g, radius: h.radius * g * handleScale }))
  }
  return JSON.stringify(spec)
}

/** The resize spec at `size`; the automatic facet count follows
 *  `facetSize` (see `specJson`). */
export function editProfileJson(s: EditStage, size: number, k: number, facetSize = size): string | null {
  const settings = getFilletSettings()
  const kind =
    s.kindOfBlend === 'chamfer' ? 'chamfer' : s.kindOfBlend === 'profile' ? 'shape' : 'round'
  if (kind === 'chamfer') {
    return JSON.stringify({ kind: 'chamfer', setback_a: size * k, setback_b: size * k })
  }
  if (kind === 'round') {
    return JSON.stringify({
      kind: 'round',
      radius: size * k,
      segments: clampBlendSegments(settings.segmentsOverride ?? arcSegments(facetSize, Math.PI / 2)),
    })
  }
  const p = settings.profile
  if (p.kind !== 'shape') return null
  const shape = p.shape as ProfileShapeJson
  return JSON.stringify({
    kind: 'custom',
    shape,
    width: size * k,
    arc_segments: clampBlendSegments(customArcSegments(shape, facetSize, segmentsPerTurn)),
  })
}

export function currentAmount(s: ArmedStage): Amount | null {
  if (s.typed !== '') {
    const parsed = parseCurveInput(s.typed, getLengthUnit(), getFilletSettings().profile.kind === 'chamfer')
    if (!('error' in parsed) && parsed.kind !== 'segments') return { src: 'typed', token: parsed }
  }
  return s.amount
}

export function editSize(s: EditStage): number | null {
  if (s.typed !== '') {
    const t = parseCurveInput(s.typed, getLengthUnit(), false)
    if (!('error' in t) && t.kind === 'length') return t.meters
    return null
  }
  return s.amount
}

/** The largest size a drawn corner takes: the shorter leg's setback, as
 *  a radius for a round (`r = s tan(theta/2)`) and a distance for a chamfer. */
export function cornerSizeLimit(t: CornerArm, kind: 'round' | 'chamfer'): number {
  // A hair inside the leg: the kernel refuses a tangent point on the
  // leg's far end itself.
  const s = cornerMaxSetback(t.geom) * (1 - 1e-4)
  return kind === 'round' ? cornerRadiusFromSetback(s, t.theta) : s
}

/** `sized` held at the corner's limit when it asks for more, with the
 *  limit and the size's name; null when it fits. */
export function cornerClamp(t: CornerArm, sized: Sized): { sized: Sized; limit: number; label: string } | null {
  if (sized.kind === 'round') {
    const limit = cornerSizeLimit(t, 'round')
    return sized.radius > limit ? { sized: { kind: 'round', radius: limit }, limit, label: 'Radius' } : null
  }
  if (sized.kind === 'chamfer') {
    const limit = cornerSizeLimit(t, 'chamfer')
    const over = Math.max(sized.a, sized.b)
    if (over <= limit) return null
    const k = limit / over
    return { sized: { ...sized, a: sized.a * k, b: sized.b * k }, limit, label: 'Distance' }
  }
  return null
}

export function cornerLimitText(t: CornerArm, kind: 'round' | 'chamfer'): string {
  return `${kind === 'round' ? 'Radius' : 'Distance'} limited to ${formatLengthLimit(cornerSizeLimit(t, kind))} by the shorter side.`
}
