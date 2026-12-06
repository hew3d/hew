/**
 * The chain the grips sit on, and carrying grips from one chain to another
 * when the size changes which chain a pick blends.
 */

import { chainPolyline, emptyGripState, gripStateIsActive, pointAtLength, polylineLength, type GripHandle, type GripState } from '../filletGrips'
import type { PlaneSide, V3 } from '../filletMath'
import type { ArmedStage, GripChain, SolidTarget } from './types'

/** How far a point may be from a chain and still lie on it (the segments
 *  are single precision). */
const ON_CHAIN = 1e-6

export function gripChainOf(t: SolidTarget): GripChain | null {
  const chain = t.chains[0]
  if (chain.closed || chain.edges.length === 0) return null
  const pts = chainPolyline(chain.segments)
  if (pts.length < 2) return null
  const length = polylineLength(pts)
  const bis = (a: PlaneSide, b: PlaneSide): V3 => {
    const v: V3 = [a.normal[0] + b.normal[0], a.normal[1] + b.normal[1], a.normal[2] + b.normal[2]]
    const l = Math.hypot(v[0], v[1], v[2])
    return l > 0 ? [v[0] / l, v[1] / l, v[2] / l] : [0, 0, 1]
  }
  const b = bis(t.anchor.a, t.anchor.b)
  return { key: chain.edges.join(','), pts, length, bisectors: [b, b] }
}

/** Where `p` is nearest on `pts`: the arc length and the distance. */
function project(pts: V3[], p: V3): { s: number; distance: number } {
  let best = { s: 0, distance: Number.POSITIVE_INFINITY }
  let walked = 0
  for (let i = 1; i < pts.length; i++) {
    const a = pts[i - 1]
    const e: V3 = [pts[i][0] - a[0], pts[i][1] - a[1], pts[i][2] - a[2]]
    const l2 = e[0] * e[0] + e[1] * e[1] + e[2] * e[2]
    const len = Math.sqrt(l2)
    const u = l2 > 0 ? Math.max(0, Math.min(1, ((p[0] - a[0]) * e[0] + (p[1] - a[1]) * e[1] + (p[2] - a[2]) * e[2]) / l2)) : 0
    const distance = Math.hypot(a[0] + e[0] * u - p[0], a[1] + e[1] * u - p[1], a[2] + e[2] * u - p[2])
    if (distance < best.distance) best = { s: walked + len * u, distance }
    walked += len
  }
  return best
}

/** The chain the grips sit on while `t` blends as `view`: world objects with
 *  one open chain. Null where there is none, as for a face pick's loop once a
 *  size has taken part of it away. */
export function gripChainFor(t: SolidTarget, view: SolidTarget): GripChain | null {
  if (t.frame.instance !== null || t.chains.length !== 1) return null
  if (view !== t && view.picks[0]?.seeds.length !== 1) return null
  return gripChainOf(view)
}

/** `g`, set on `from`, as `view` of `t` takes it. */
export function gripsFor(t: SolidTarget, view: SolidTarget, from: GripChain | null, g: GripState): GripState {
  if (from === null || !gripStateIsActive(g)) return g
  const to = gripChainFor(t, view)
  if (to === null) return emptyGripState()
  return to.key === from.key ? g : carryGrips(g, from, to)
}

/** The grips as the user set them, and the chain they set them on. */
export function gripsAsSet(s: ArmedStage): { grips: GripState; chain: GripChain | null } {
  const home = s.gripHome
  return home !== null && home.shown === s.grips ? { grips: home.grips, chain: home.chain } : { grips: s.grips, chain: s.gripChain }
}

/** Moves the armed grips to the chain `view` of the one target blends. A
 *  held grip keeps its chain until it is put down. True when it moved. */
export function followGripChain(s: ArmedStage, view: SolidTarget): boolean {
  const t = s.targets[0]
  if (s.targets.length !== 1 || t.kind !== 'solid') return false
  const to = gripChainFor(t, view)
  if (to?.key === s.gripChain?.key) return false
  const set = gripsAsSet(s)
  if (set.chain !== null && gripStateIsActive(set.grips)) {
    const shown = gripsFor(t, view, set.chain, set.grips)
    s.gripHome = { chain: set.chain, grips: set.grips, shown }
    s.grips = shown
  } else s.gripHome = null
  s.gripChain = to
  s.gripHover = null
  const g = s.active
  if ((g.kind === 'handlePos' || g.kind === 'handleRadius') && s.grips.handles[g.index] === undefined) {
    s.active = { kind: 'radius' }
    s.gripTyped = ''
  }
  return true
}

/**
 * `g`, placed along `from`, as it reads along `to` (one of the two runs
 * along part of the other). A grip keeps its place in the model. A stop on a
 * part `to` no longer has is dropped, since the blend ends before it; a
 * radius point there moves to the nearer end of `to`.
 */
export function carryGrips(g: GripState, from: GripChain, to: GripChain): GripState {
  const flipped = project(to.pts, from.pts[0]).s > project(to.pts, from.pts[from.pts.length - 1]).s
  const endOn = (end: 'start' | 'end'): 'start' | 'end' => (flipped === (end === 'start') ? 'end' : 'start')
  const out = emptyGripState()
  for (const end of ['start', 'end'] as const) {
    const d = g.stops[end]
    if (!(d > 0)) continue
    const at = project(to.pts, pointAtLength(from.pts, end === 'start' ? d : from.length - d))
    if (at.distance > ON_CHAIN) continue
    const there = endOn(end)
    const left = there === 'start' ? at.s : to.length - at.s
    if (left > ON_CHAIN && left < to.length - ON_CHAIN) out.stops[there] = left
  }
  const handles: GripHandle[] = []
  const atEnd = (h: GripHandle): boolean => h.at <= 1e-9 || h.at >= from.length - 1e-9
  // The end radii first: they keep their ends.
  for (const h of [...g.handles].sort((a, b) => Number(atEnd(b)) - Number(atEnd(a)))) {
    let at: number
    if (atEnd(h)) at = endOn(h.at <= 1e-9 ? 'start' : 'end') === 'start' ? 0 : to.length
    else {
      const found = project(to.pts, pointAtLength(from.pts, h.at))
      at = found.distance > ON_CHAIN ? (found.s < to.length / 2 ? 0 : to.length) : found.s
    }
    if (!handles.some((x) => Math.abs(x.at - at) < ON_CHAIN)) handles.push({ at, radius: h.radius })
  }
  handles.sort((a, b) => a.at - b.at)
  return { ...out, handles }
}
