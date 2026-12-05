/**
 * Loose lines: drawn segments selected out of a shape that move, or are
 * copied, without the rest of it. In their own plane the drafting engine
 * takes any subset of edge keys; leaving the plane goes through the free
 * sketch that stores them, which the kernel only moves island by island.
 * These helpers cut a sketch down to, or away from, the selected segments.
 */

import type { Scene as WasmScene } from '../wasm/loader'
import { applyAffine3x4, invertAffine3x4, type V3 } from '../viewport/geoHelpers'
import { planeOfCtx, sketchOfCtx, type PlaneEdge } from './planeUnits'

export type Seg = readonly [V3, V3]

/** How close a point must be to a segment to count as on it (m). */
const EPS = 1e-6

/** The component instance a context is inside, or `null`. */
export function instanceOfCtx(ctx: string): bigint | null {
  return planeOfCtx(ctx)?.instance ?? sketchOfCtx(ctx)?.instance ?? null
}

/** Where `p` falls along `a`-`b` (0 to 1), or `null` when it is off it. */
function paramOn(p: V3, [a, b]: Seg): number | null {
  const d: V3 = [b[0] - a[0], b[1] - a[1], b[2] - a[2]]
  const len2 = d[0] * d[0] + d[1] * d[1] + d[2] * d[2]
  if (len2 === 0) return null
  const t = Math.max(0, Math.min(1, ((p[0] - a[0]) * d[0] + (p[1] - a[1]) * d[1] + (p[2] - a[2]) * d[2]) / len2))
  const off = Math.hypot(p[0] - a[0] - t * d[0], p[1] - a[1] - t * d[1], p[2] - a[2] - t * d[2])
  return off <= EPS ? t : null
}

/** True when `piece` lies wholly on `line`. */
export function liesOn(piece: Seg, line: Seg): boolean {
  return paramOn(piece[0], line) !== null && paramOn(piece[1], line) !== null
}

/** `line` cut into the parts `pieces` lie over (`on`) and the rest (`off`). */
function splitSegment(line: Seg, pieces: readonly Seg[]): { on: Seg[]; off: Seg[] } {
  const [a, b] = line
  const length = Math.hypot(b[0] - a[0], b[1] - a[1], b[2] - a[2])
  const slack = EPS / Math.max(length, EPS)
  const spans: [number, number][] = []
  for (const p of pieces) {
    const s = paramOn(p[0], line)
    const t = paramOn(p[1], line)
    if (s !== null && t !== null && Math.abs(t - s) > slack) spans.push([Math.min(s, t), Math.max(s, t)])
  }
  spans.sort((x, y) => x[0] - y[0])
  const at = (t: number): V3 => {
    if (t <= slack) return a
    if (t >= 1 - slack) return b
    return [a[0] + t * (b[0] - a[0]), a[1] + t * (b[1] - a[1]), a[2] + t * (b[2] - a[2])]
  }
  const on: Seg[] = []
  const off: Seg[] = []
  let done = 0
  for (const [s, t] of spans) {
    if (t - done <= slack) continue
    if (s - done > slack) off.push([at(done), at(s)])
    on.push([at(Math.max(s, done)), at(t)])
    done = t
  }
  if (1 - done > slack) off.push([at(done), b])
  return { on, off }
}

/** The world endpoints of a sketch edge (a definition sketch's through
 *  `instance`). */
function edgeEnds(scene: WasmScene, instance: bigint | null, sketch: bigint, edge: bigint): Seg {
  const e = instance === null
    ? scene.sketch_edge_endpoints(sketch, edge)
    : scene.sketch_edge_endpoints_in_instance(instance, sketch, edge)
  if (e === undefined) throw new Error('StaleReference: could not find the line to move; nothing was changed')
  return [[e[0], e[1], e[2]], [e[3], e[4], e[5]]]
}

/** The map from world points into the frame `instance`'s sketches are stored
 *  in (the identity for world drawing), as a 3x4 affine. */
export function toSketchFrame(scene: WasmScene, instance: bigint | null): Float64Array {
  if (instance === null) return new Float64Array([1, 0, 0, 0, 0, 1, 0, 0, 0, 0, 1, 0])
  const pose = scene.instance_pose(instance)
  const inverse = pose === undefined ? null : invertAffine3x4(pose)
  if (inverse === null) throw new Error('StaleReference: the component instance holding this shape is gone')
  return Float64Array.from(inverse)
}

/** `p` mapped into `sketch`'s frame and set exactly on its plane. */
export function onSketchPlane(scene: WasmScene, sketch: bigint, frame: Float64Array, p: V3): V3 {
  const q = applyAffine3x4(frame, p)
  const pl = scene.sketch_plane(sketch)
  if (pl === undefined) throw new Error('StaleReference: the sketch holding this line is gone')
  const d = (q[0] - pl[0]) * pl[3] + (q[1] - pl[1]) * pl[4] + (q[2] - pl[2]) * pl[5]
  return [q[0] - d * pl[3], q[1] - d * pl[4], q[2] - d * pl[5]]
}

/** The edges of these islands of `sketch`. */
export function islandEdges(scene: WasmScene, sketch: bigint, islands: Iterable<bigint>): bigint[] {
  return [...islands].flatMap((i) => [...scene.sketch_island_edges(sketch, i)])
}

/**
 * Cut `edges` of `sketch` down to the parts under `pieces` (`keep` 'on') or
 * to the parts not under them ('off'). An edge that survives whole is not
 * touched, so its curve identity stays. Records one sketch gesture.
 */
export function retainLines(
  scene: WasmScene,
  instance: bigint | null,
  sketch: bigint,
  edges: readonly bigint[],
  pieces: readonly Seg[],
  keep: 'on' | 'off',
): void {
  const cut: bigint[] = []
  const redraw: Seg[] = []
  for (const edge of edges) {
    const parts = splitSegment(edgeEnds(scene, instance, sketch, edge), pieces)
    if (parts[keep === 'on' ? 'off' : 'on'].length === 0) continue
    cut.push(edge)
    redraw.push(...parts[keep])
  }
  if (cut.length === 0) return
  const frame = toSketchFrame(scene, instance)
  scene.sketch_begin_gesture(sketch)
  try {
    for (const edge of cut) scene.sketch_remove_edge(sketch, edge).free()
    for (const [a, b] of redraw) {
      const p = onSketchPlane(scene, sketch, frame, a)
      const q = onSketchPlane(scene, sketch, frame, b)
      scene.sketch_add_segment(sketch, p[0], p[1], p[2], q[0], q[1], q[2]).free()
    }
  } finally {
    scene.sketch_end_gesture(sketch)
  }
}

/** The islands of one free sketch holding lines that move without the rest
 *  of their shape. */
export interface LooseSketch {
  sketch: bigint
  instance: bigint | null
  /** Every island of the sketch holding a selected line. */
  islands: bigint[]
  /** The selected lines stored in this sketch (listing edges, world). */
  edges: PlaneEdge[]
}

/**
 * Sort the free sketches storing `edges` (listed in context `ctx`) into
 * those whose touched islands are wholly selected (they move as islands) and
 * those with an island only partly selected (`loose`).
 */
export function sortFreeSketches(
  scene: WasmScene,
  ctx: string,
  edges: readonly PlaneEdge[],
): { whole: { sketch: bigint; islands: bigint[] }[]; loose: LooseSketch[] } {
  const instance = instanceOfCtx(ctx)
  const bySketch = new Map<bigint, PlaneEdge[]>()
  for (const e of edges) {
    if (e.store.kind !== 'free') continue
    const list = bySketch.get(e.store.sketch) ?? []
    list.push(e)
    bySketch.set(e.store.sketch, list)
  }
  const whole: { sketch: bigint; islands: bigint[] }[] = []
  const loose: LooseSketch[] = []
  for (const [sketch, mine] of bySketch) {
    const pieces = mine.map((e) => [e.a, e.b] as Seg)
    const islands: bigint[] = []
    const found = new Set<Seg>()
    let partial = false
    for (const island of scene.sketch_island_ids(sketch)) {
      const lines = [...scene.sketch_island_edges(sketch, island)].map((e) => edgeEnds(scene, instance, sketch, e))
      let touched = false
      for (const piece of pieces) {
        if (!lines.some((line) => liesOn(piece, line))) continue
        found.add(piece)
        touched = true
      }
      if (!touched) continue
      islands.push(island)
      if (lines.some((line) => splitSegment(line, pieces).off.length > 0)) partial = true
    }
    if (found.size < pieces.length) {
      throw new Error('StaleReference: could not find the line to move out of its plane; nothing was changed')
    }
    if (partial) loose.push({ sketch, instance, islands, edges: mine })
    else whole.push({ sketch, islands })
  }
  return { whole, loose }
}

/**
 * Inside a component, take the islands of `lift` that are selected whole out
 * of it: the kernel moves those as islands, which keeps everything their
 * sketch carries, so only the partly selected ones are cut loose.
 */
export function apartWholeIslands(scene: WasmScene, lift: LooseSketch): { whole: bigint[]; rest: LooseSketch } {
  const pieces = lift.edges.map((e) => [e.a, e.b] as Seg)
  const whole: bigint[] = []
  const partly: bigint[] = []
  const lines: Seg[] = []
  for (const island of lift.islands) {
    const mine = islandEdges(scene, lift.sketch, [island]).map((e) => edgeEnds(scene, lift.instance, lift.sketch, e))
    if (mine.every((line) => splitSegment(line, pieces).off.length === 0)) {
      whole.push(island)
    } else {
      partly.push(island)
      lines.push(...mine)
    }
  }
  const edges = lift.edges.filter((e) => lines.some((line) => liesOn([e.a, e.b], line)))
  return { whole, rest: { ...lift, islands: partly, edges } }
}

/** The circle, in the definition's own frame, of the curve holding `piece`
 *  in a definition sketch, or `null` when no circle does. Read there it is
 *  exact under any placement, an unevenly scaled one included. */
export function definitionCircle(scene: WasmScene, lift: LooseSketch, piece: Seg): { center: V3; radius: number } | null {
  for (const edge of islandEdges(scene, lift.sketch, lift.islands)) {
    if (!liesOn(piece, edgeEnds(scene, lift.instance, lift.sketch, edge))) continue
    const curve = scene.sketch_edge_curve(lift.sketch, edge)
    const geom = curve === undefined ? undefined : scene.sketch_curve_geom(lift.sketch, curve)
    return geom === undefined ? null : { center: [geom[0], geom[1], geom[2]], radius: geom[3] }
  }
  return null
}

/**
 * Refuse to draw lines into a new sketch of a definition when that could
 * drop tags: the kernel offers no way to read a sketch's tags or to give them
 * to another, and a document with no tag registered has none to lose.
 */
export function refuseIfTagsCouldBeLost(scene: WasmScene): void {
  if (scene.tag_meta_paths().length === 0) return
  throw new Error('DrawingKeepsTags: these lines cannot leave their plane inside this component without losing tags')
}
