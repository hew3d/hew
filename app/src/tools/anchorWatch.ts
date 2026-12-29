/**
 * What a picked point is held on, so a tool that keeps the point can tell
 * whether an undo, a redo or an outside write moved it. Tape Measure and
 * Protractor share it.
 */

import type { Snap } from './types'
import type { Scene as WasmScene } from '../wasm/loader'
import { nodeStamp, type DefStamps } from './targetStamp'
import { MAKING_TOL } from './tolerance'

/** Whether `snap` is an edge-crossing snap (`SnapKind::Intersection` —
 *  "intersection" across the wasm boundary): a first click there measures
 *  from the point rather than starting a parallel guide. */
export function isCrossingSnap(snap: Snap | null): boolean {
  return snap !== null && snap.kind === 'intersection'
}

/** What real geometry a snap landed on, for the scoped-rescale arm gate —
 *  `null` for the ground/plane fallback, or
 *  one that reports none of `sketch`/`instance`/`object` (shouldn't happen
 *  for an on-geometry snap in practice, but treated as unattributable —
 *  never assumed in-scope — if it ever does). */
export type GeometryAttribution =
  | { kind: 'sketch'; sketch: bigint }
  | { kind: 'instance'; instance: bigint }
  | { kind: 'object'; object: bigint }
  | null

/** Read a snap's own geometry attribution (`sketch`/`instance`/`object` —
 *  the same fields `SnapJs` already reports for any real pick), `null` on the
 *  ground/plane fallback. A sketch-edge/region/curve snap attributes to its
 *  sketch; an object snap that also carries an `instance` (geometry reached
 *  through a placed component) attributes to that PLACEMENT, since that is
 *  what a session's `instanceIds` scope tracks — the defining object lives
 *  in the instance's definition, not the world.
 *
 *  An edge crossing (`isCrossingSnap`) is unattributable: the snap carries
 *  only the FIRST crossed edge's provenance (the second edge's never crosses
 *  the wasm boundary), while the point also lies on the other edge, which
 *  may be outside an open session. So a crossing never anchors a scoped
 *  rescale, at either end; with no session open, null still passes. */
export function attributionOf(snap: Snap): GeometryAttribution {
  if (snap.kind === 'ground' || snap.kind === 'plane') return null
  if (isCrossingSnap(snap)) return null
  // The line where two owners' faces meet, and its midpoint, lie on both
  // faces and carry only the first's provenance: unattributable, exactly
  // as a crossing.
  if (snap.meetingLine !== undefined) return null
  if (snap.sketch !== undefined) return { kind: 'sketch', sketch: snap.sketch }
  if (snap.instance !== undefined) return { kind: 'instance', instance: snap.instance }
  if (snap.object !== undefined) return { kind: 'object', object: snap.object }
  return null
}

/** The state of whatever an on-geometry point was picked on: its owner when
 *  the snap names one, else the whole model. `null` when it cannot be read. */
export function anchorStamp(scene: WasmScene, attr: GeometryAttribution, defs: DefStamps = new Map()): string | null {
  const object = (id: bigint): string => (scene.node_is_live(0, id) ? nodeStamp(scene, { kind: 'object', id }, defs) : 'gone')
  const instance = (id: bigint): string => (scene.node_is_live(2, id) ? nodeStamp(scene, { kind: 'instance', id }, defs) : 'gone')
  const sketch = (id: bigint): string => {
    try {
      return String(scene.sketch_lines(id))
    } catch {
      return 'gone'
    }
  }
  try {
    if (attr?.kind === 'object') return object(attr.object)
    if (attr?.kind === 'instance') return instance(attr.instance)
    if (attr?.kind === 'sketch') return sketch(attr.sketch)
    return [
      ...Array.from(scene.object_ids(), object),
      ...Array.from(scene.instance_ids(), instance),
      ...Array.from(scene.sketch_ids(), sketch),
    ].join(';')
  } catch {
    return null
  }
}

/** Watches what a snap was on (the line a parallel guide is offset from, a
 *  crossing, a guide). A drawing axis never moves. Answers whether it has
 *  moved or gone since. */
export function watchSource(scene: WasmScene, snap: Snap): () => boolean {
  if (snap.kind === 'on-axis') return () => false
  const attr = attributionOf(snap)
  // The snap names no guide, so any guide moved or gone counts.
  if (snap.kind === 'on-guide') return watchGuides(scene, scene.guide_ids?.() ?? [])
  const was = anchorStamp(scene, attr)
  return () => was !== null && anchorStamp(scene, attr) !== was
}

/** Watches `guides`: whether any has moved or gone. One added does not count. */
function watchGuides(scene: WasmScene, guides: Iterable<bigint>): () => boolean {
  const stamp = (id: bigint) => `${id}:${String(scene.guide_geometry(id))}`
  let was: [bigint, string][]
  try {
    was = Array.from(guides, (id) => [id, stamp(id)])
  } catch {
    return () => false
  }
  return () => {
    try {
      const live = new Set(scene.guide_ids())
      return was.some(([id, before]) => !live.has(id) || stamp(id) !== before)
    } catch {
      return true
    }
  }
}

/** The guides that make `snap` the point it is, which the snap does not name:
 *  the guide points and guide ends at it, and the guide lines through it. */
function guidesAt(scene: WasmScene, snap: Snap): { ends: bigint[]; through: bigint[] } {
  const ends: bigint[] = []
  const through: bigint[] = []
  const at = (x: number, y: number, z: number) => Math.hypot(x - snap.x, y - snap.y, z - snap.z) <= MAKING_TOL
  for (const id of scene.guide_ids?.() ?? []) {
    const g = scene.guide_geometry(id)
    if (g === undefined) continue
    if (g.length === 3) {
      if (at(g[0], g[1], g[2])) ends.push(id)
      continue
    }
    const [x, y, z, dx, dy, dz, from, to] = g
    const along = ((snap.x - x) * dx + (snap.y - y) * dy + (snap.z - z) * dz) / (dx * dx + dy * dy + dz * dz)
    if (!at(x + dx * along, y + dy * along, z + dz * along)) continue
    through.push(id)
    if ([from, to].some((e) => Number.isFinite(e) && at(x + dx * e, y + dy * e, z + dz * e))) ends.push(id)
  }
  return { ends, through }
}

/** Watches the guides a point is on that nothing else in the snap names: a
 *  guide point, a guide's end, or a crossing of guides. */
export function watchGuidePoint(scene: WasmScene, snap: Snap): () => boolean {
  const { ends, through } = guidesAt(scene, snap)
  return watchGuides(scene, isCrossingSnap(snap) ? through : ends)
}

/** The open drawings with a corner at `snap`, which the snap does not name. */
function drawingsAt(scene: WasmScene, snap: Snap): bigint[] {
  return Array.from(scene.sketch_ids()).filter((sketch) => {
    const lines = scene.sketch_lines(sketch)
    for (let i = 0; i + 2 < lines.length; i += 3) {
      if (Math.hypot(lines[i] - snap.x, lines[i + 1] - snap.y, lines[i + 2] - snap.z) <= MAKING_TOL) return true
    }
    return false
  })
}

/** Watches what a picked point is on. A point on empty ground, or on nothing
 *  the model holds, is never moved. */
export function watchPoint(scene: WasmScene, snap: Snap): () => boolean {
  if (isCrossingSnap(snap)) {
    // Two guides make the point by themselves. With fewer, the model has a
    // part in it too.
    const { through } = guidesAt(scene, snap)
    const guides = watchGuides(scene, through)
    if (through.length >= 2) return guides
    const model = watchSource(scene, snap)
    return () => guides() || model()
  }
  if (snap.kind === 'on-guide' || snap.meetingLine !== undefined || attributionOf(snap) !== null) {
    return watchSource(scene, snap)
  }
  if (snap.kind !== 'endpoint') return () => false
  const guides = watchGuidePoint(scene, snap)
  const sketches = drawingsAt(scene, snap)
  const read = (): string => {
    const defs: DefStamps = new Map()
    return sketches.map((sketch) => anchorStamp(scene, { kind: 'sketch', sketch }, defs)).join(';')
  }
  const was = read()
  return () => guides() || read() !== was
}
