/**
 * The part of `tools/planeUnits.ts` the renderer needs: the parsed plane
 * listing, its per-revision cache, an object's drawing planes and the
 * all-edges-drawn test. Pure (no i18n, no tool code), so `SceneRenderer` and
 * the embeddable viewer can import it. `planeUnits.ts` re-exports it; see
 * there for what a plane context is and when the cache is dropped.
 */

import type { V3 } from '../viewport/geoHelpers'

const ROUND = 1e12

function r12(x: number): number {
  const v = Math.round(x * ROUND) / ROUND
  return v === 0 ? 0 : v // fold -0
}

/** A plane in the canonical form `[px,py,pz,nx,ny,nz]`: unit normal, the
 *  point the plane's closest to the world origin, everything rounded. `null`
 *  for a zero or non-finite normal. */
export function canonicalPlane(point: readonly number[], normal: readonly number[]): [number, number, number, number, number, number] | null {
  const len = Math.hypot(normal[0], normal[1], normal[2])
  if (!(len > 0) || !Number.isFinite(len)) return null
  const nx = r12(normal[0] / len)
  const ny = r12(normal[1] / len)
  const nz = r12(normal[2] / len)
  const d = point[0] * nx + point[1] * ny + point[2] * nz
  return [r12(nx * d), r12(ny * d), r12(nz * d), nx, ny, nz]
}

// ── Parsed listing ──────────────────────────────────────────────────────────

export type DraftStore =
  | { kind: 'topology'; object: bigint }
  | { kind: 'owned'; object: bigint; sketch: bigint }
  /** `detached`: the sketch is a detached shape — in no plane's arrangement,
   *  its own drafting context (separate-shapes design D5). */
  | { kind: 'free'; sketch: bigint; detached?: true }

export interface PlaneEdge {
  key: string
  a: V3
  b: V3
  store: DraftStore
  curve: { center: V3; radius: number | null } | null
}

/** A CURVE RUN: the piece of one circle, arc, or regular polygon a click
 *  selects — its facets reachable through points nothing else uses. A circle
 *  other drawing crosses is several runs sharing one `curveKey`. */
export interface PlaneCurveRun {
  key: string
  curveKey: string
  kind: 'circle' | 'polygon'
  center: V3
  /** `null` for a circle inside a non-uniformly scaled instance (an ellipse). */
  radius: number | null
  edges: string[]
}

export interface PlaneUnit {
  key: string
  edges: PlaneEdge[]
  curves: PlaneCurveRun[]
}

export interface PlaneRegion {
  key: string
  outer: V3[]
  holes: V3[][]
  over: { object: bigint; face: bigint | null; why?: 'sliver' | 'other' } | null
  extrude: { sketch: bigint; region: bigint } | null
}

export interface PlaneUnits {
  ctx: string
  units: PlaneUnit[]
  regions: PlaneRegion[]
  unitByKey: Map<string, PlaneUnit>
  edgeByKey: Map<string, { unit: PlaneUnit; edge: PlaneEdge }>
  runByKey: Map<string, { unit: PlaneUnit; run: PlaneCurveRun }>
  /** The run each edge belongs to (circle, arc, or polygon edges only). */
  runOfEdge: Map<string, PlaneCurveRun>
  regionByKey: Map<string, PlaneRegion>
}

/** The slice of the wasm `Scene` the listing needs. */
export interface PlaneUnitsScene {
  plane_units_json(ctx: string): string
  /** A sketch's plane (a detached sketch's own context has no plane string). */
  sketch_plane?(sketch: bigint): Float64Array | undefined
  pick_plane_unit?(ctx: string, ray: Float64Array, tolerance: number): string
  history_generation?(): bigint
}

function v3(x: unknown): V3 {
  const a = x as number[]
  return [Number(a[0]), Number(a[1]), Number(a[2])]
}

function parseStore(s: Record<string, unknown>): DraftStore {
  if (s.kind === 'topology') return { kind: 'topology', object: BigInt(s.object as number) }
  if (s.kind === 'owned') return { kind: 'owned', object: BigInt(s.object as number), sketch: BigInt(s.sketch as number) }
  const sketch = BigInt(s.sketch as number)
  return s.detached === true ? { kind: 'free', sketch, detached: true } : { kind: 'free', sketch }
}

/** Parse `plane_units_json`. Malformed entries are skipped, never thrown on —
 *  a render or pick must not die on one odd entry. */
export function parsePlaneUnits(ctx: string, json: string): PlaneUnits {
  const out: PlaneUnits = {
    ctx,
    units: [],
    regions: [],
    unitByKey: new Map(),
    edgeByKey: new Map(),
    runByKey: new Map(),
    runOfEdge: new Map(),
    regionByKey: new Map(),
  }
  let raw: { units?: unknown[]; regions?: unknown[] }
  try {
    raw = JSON.parse(json) as { units?: unknown[]; regions?: unknown[] }
  } catch {
    return out
  }
  for (const u of raw.units ?? []) {
    const ur = u as { key?: string; edges?: unknown[] }
    if (typeof ur.key !== 'string' || !Array.isArray(ur.edges)) continue
    const unit: PlaneUnit = { key: ur.key, edges: [], curves: [] }
    for (const e of ur.edges) {
      const er = e as Record<string, unknown>
      if (typeof er.key !== 'string' || typeof er.store !== 'object' || er.store === null) continue
      const c = er.curve as { center?: unknown; radius?: unknown } | null
      const edge: PlaneEdge = {
        key: er.key,
        a: v3(er.a),
        b: v3(er.b),
        store: parseStore(er.store as Record<string, unknown>),
        curve: c !== null && c !== undefined && c.center !== undefined
          ? { center: v3(c.center), radius: c.radius === null || c.radius === undefined ? null : Number(c.radius) }
          : null,
      }
      unit.edges.push(edge)
      out.edgeByKey.set(edge.key, { unit, edge })
    }
    for (const c of (ur as { curves?: unknown[] }).curves ?? []) {
      const cr = c as Record<string, unknown>
      if (typeof cr.key !== 'string' || typeof cr.curve_key !== 'string' || !Array.isArray(cr.edges)) continue
      const run: PlaneCurveRun = {
        key: cr.key,
        curveKey: cr.curve_key,
        kind: cr.kind === 'polygon' ? 'polygon' : 'circle',
        center: v3(cr.center),
        radius: cr.radius === null || cr.radius === undefined ? null : Number(cr.radius),
        edges: (cr.edges as unknown[]).filter((k): k is string => typeof k === 'string'),
      }
      unit.curves.push(run)
      out.runByKey.set(run.key, { unit, run })
      for (const k of run.edges) out.runOfEdge.set(k, run)
    }
    out.units.push(unit)
    out.unitByKey.set(unit.key, unit)
  }
  for (const r of raw.regions ?? []) {
    const rr = r as Record<string, unknown>
    if (typeof rr.key !== 'string') continue
    const over = rr.over as { object: number; face: number | null; why?: string } | null
    const ex = rr.extrude as { sketch: number; region: number } | null
    const region: PlaneRegion = {
      key: rr.key,
      outer: ((rr.outer as unknown[]) ?? []).map(v3),
      holes: ((rr.holes as unknown[][]) ?? []).map((h) => h.map(v3)),
      over: over !== null && over !== undefined
        ? {
          object: BigInt(over.object),
          face: over.face === null || over.face === undefined ? null : BigInt(over.face),
          ...(over.why === 'sliver' || over.why === 'other' ? { why: over.why } : {}),
        }
        : null,
      extrude: ex !== null && ex !== undefined
        ? { sketch: BigInt(ex.sketch), region: BigInt(ex.region) }
        : null,
    }
    out.regions.push(region)
    out.regionByKey.set(region.key, region)
  }
  return out
}

// ── Cache ───────────────────────────────────────────────────────────────────

interface CacheEntry {
  scene: PlaneUnitsScene
  gen: string | null
  byCtx: Map<string, PlaneUnits | null>
}
let cache: CacheEntry | null = null

/** Drop every cached listing (the document changed in a way history does not
 *  show: a hide/unhide, a scene refresh). */
export function invalidatePlaneUnits(): void {
  cache = null
  allCache = null
}

function genOf(scene: PlaneUnitsScene): string | null {
  try {
    return scene.history_generation !== undefined ? scene.history_generation().toString() : null
  } catch {
    return null
  }
}

/** The drawing on `ctx`'s plane, cached until the document changes. `null`
 *  when the context is stale or the kernel refuses the listing. */
/** Puts one plane's listing, read some other way (the whole document's in
 *  one call), where `readPlaneUnits` finds it for this document revision. */
export function seedPlaneUnits(scene: PlaneUnitsScene, ctx: string, pu: PlaneUnits | null): void {
  const gen = genOf(scene)
  if (gen === null) return
  if (cache === null || cache.scene !== scene || cache.gen !== gen) {
    cache = { scene, gen, byCtx: new Map() }
  }
  cache.byCtx.set(ctx, pu)
}

export function readPlaneUnits(scene: PlaneUnitsScene, ctx: string): PlaneUnits | null {
  const gen = genOf(scene)
  if (cache === null || cache.scene !== scene || cache.gen !== gen || gen === null) {
    cache = { scene, gen, byCtx: new Map() }
  }
  if (gen !== null && cache.byCtx.has(ctx)) return cache.byCtx.get(ctx) ?? null
  let pu: PlaneUnits | null
  try {
    pu = parsePlaneUnits(ctx, scene.plane_units_json(ctx))
  } catch {
    pu = null
  }
  if (gen !== null) cache.byCtx.set(ctx, pu)
  return pu
}

/** One entry of `plane_units_all_json`: a plane's listing, or a detached
 *  sketch's own (`sketch` set — such a shape is in no plane's arrangement). */
export interface AllListingEntry {
  plane: number[]
  sketch?: number
  detached?: boolean
  /** Drawing outside the open editing session: a separate, dimmed listing
   *  that shares its plane (or is a detached sketch) with the session's
   *  ordinary entry and is never opened for editing. */
  context?: boolean
  units: unknown
}

let allCache: { scene: unknown; gen: string | null; entries: AllListingEntry[] } | null = null

/** The whole document's free drawing in one kernel read, parsed once per
 *  document revision (the Outliner, Select All, a marquee, and the tools'
 *  detached-sketch checks all share it). */
export function readAllListings(scene: { plane_units_all_json?(): string; history_generation?(): bigint }): AllListingEntry[] {
  if (scene.plane_units_all_json === undefined) return []
  const gen = genOf(scene as PlaneUnitsScene)
  if (allCache !== null && gen !== null && allCache.scene === scene && allCache.gen === gen) return allCache.entries
  let entries: AllListingEntry[] = []
  try {
    entries = JSON.parse(scene.plane_units_all_json()) as AllListingEntry[]
  } catch {
    entries = []
  }
  allCache = { scene, gen, entries }
  return entries
}

/** Every detached sketch of the world frame (separate-shapes design D16).
 *  Empty for a host without the batch listing. */
export function detachedSketchIds(scene: { plane_units_all_json?(): string; history_generation?(): bigint }): ReadonlySet<bigint> {
  const out = new Set<bigint>()
  for (const e of readAllListings(scene)) {
    if (e.context !== true && e.detached === true && typeof e.sketch === 'number') out.add(BigInt(e.sketch))
  }
  return out
}

// ── Geometry ────────────────────────────────────────────────────────────────

export const near = (p: V3, q: V3, eps: number): boolean =>
  Math.abs(p[0] - q[0]) <= eps && Math.abs(p[1] - q[1]) <= eps && Math.abs(p[2] - q[2]) <= eps

export function pointSegDist(p: V3, a: V3, b: V3): number {
  const abx = b[0] - a[0], aby = b[1] - a[1], abz = b[2] - a[2]
  const l2 = abx * abx + aby * aby + abz * abz
  const t = l2 > 0 ? Math.max(0, Math.min(1, ((p[0] - a[0]) * abx + (p[1] - a[1]) * aby + (p[2] - a[2]) * abz) / l2)) : 0
  return Math.hypot(p[0] - (a[0] + abx * t), p[1] - (a[1] + aby * t), p[2] - (a[2] + abz * t))
}

/** Whether every segment of `ring` lies along drawing edges (sampled along
 *  its length, so a segment spanning several collinear edges still counts).
 *  A segment on a solid's own boundary edge has no drawing edge under it. */
export function ringAllDrawn(pu: PlaneUnits, ring: readonly V3[]): boolean {
  const all: PlaneEdge[] = []
  for (const u of pu.units) all.push(...u.edges)
  const n = ring.length
  if (n < 2) return false
  for (let i = 0; i < n; i++) {
    const a = ring[i], b = ring[(i + 1) % n]
    const len = Math.hypot(b[0] - a[0], b[1] - a[1], b[2] - a[2])
    const eps = Math.max(1e-7, len * 1e-6)
    for (const t of [0.1, 0.3, 0.5, 0.7, 0.9]) {
      const p: V3 = [a[0] + (b[0] - a[0]) * t, a[1] + (b[1] - a[1]) * t, a[2] + (b[2] - a[2]) * t]
      if (!all.some((e) => pointSegDist(p, e.a, e.b) <= eps)) return false
    }
  }
  return true
}

/** The planes `object` carries drawing on, in its OWN frame, as canonical
 *  `[px,py,pz,nx,ny,nz]` tuples. Empty for a stale or hidden object, or a
 *  scene that cannot answer. */
export function objectDrawingPlanes(
  scene: { object_drawing_planes?(object: bigint): ArrayLike<number> },
  object: bigint,
): [number, number, number, number, number, number][] {
  if (scene.object_drawing_planes === undefined) return []
  let flat: ArrayLike<number>
  try {
    flat = scene.object_drawing_planes(object)
  } catch {
    return []
  }
  const out: [number, number, number, number, number, number][] = []
  for (let i = 0; i + 5 < flat.length; i += 6) {
    const p = canonicalPlane([flat[i], flat[i + 1], flat[i + 2]], [flat[i + 3], flat[i + 4], flat[i + 5]])
    if (p !== null) out.push(p)
  }
  return out
}

/** The object-scoped context of one of `object`'s drawing planes: that plane
 *  in the object's own frame, only that object's drawing taking part. */
export function ctxOfObjectPlane(plane: readonly number[], object: bigint): string {
  return JSON.stringify({ plane: [...plane], object: Number(object) })
}
