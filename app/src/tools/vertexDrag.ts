/**
 * vertexDrag — the shared parts of dragging ONE drawing vertex, used by the
 * Edit Vertex tool and by Move when its click lands on a point of the
 * drawing (SketchUp's Move on a hovered endpoint).
 *
 * The drawing on a plane is the same whether it lives on the ground, in a
 * free sketch, or on a solid's face (docs/agents/ARCHITECTURE.md 2.4), so a
 * vertex is picked from the plane's `plane_units_json` listing and moved by
 * ONE draft on that context, which arranges where it lands exactly as
 * drawing those lines there would. A solid's own corners are not drawing
 * vertices and never pick.
 */

import { t } from '@lingui/core/macro'
import * as THREE from 'three'
import type { Ray } from '../viewport/math'
import type { Scene as WasmScene } from '../wasm/loader'
import { applyAffine3x4 } from '../viewport/geoHelpers'
import { applyDimensionCarry, planDimensionCarry } from './carryDimensions'
import { runDraft } from './draftCommit'
import { nodeRefFromJs } from '../panels/treeModel'
import { drawPlaneThrough } from './drawPlane'
import { inHistoryBracket } from './transformSelection'
import {
  ctxOfFace,
  ctxOfSketch,
  ctxOfSketchUnits,
  keysToArray,
  planeOfCtx,
  planeOfCtxIn,
  readPlaneUnits,
  sketchOfCtx,
  type PlaneUnitsScene,
} from './planeUnits'
import { parsePlaneUnits, readAllListings } from './planeUnitsCore'
import { lockHintFor, lockHintForPick, type LockHint } from '../lock/lockModel'
import { sketchPickRadius } from './pickPolicy'
import type { EditContext } from './types'

/** Fraction of the pick depth within which the ray counts as ON a vertex
 *  (about eight pixels at the default view). */
const VERTEX_PICK_FRACTION = 0.01
/** The wider reach (radians) of the kernel's sketch-point pick, used when a
 *  visible face point stands in for a hidden sketch point. */
const SKETCH_POINT_CONE = 0.02
/** How much nearer (meters) a face must be than a point to hide it. */
const HIDDEN_DEPTH = 1e-4
/** Distance (meters) within which two listed endpoints are the same vertex. */
export const VERTEX_EPSILON = 1e-6
/** How far off its plane (meters) a destination still counts as on it: the
 *  kernel's making tolerance (`tol::MAKING`). */
const IN_PLANE_EPS = 1e-5
/** How far, per meter from the origin, a single-precision drawn point may
 *  lie from the same point as listed. */
const LISTED_REACH = 1e-6
/** How far off one plane (meters) two lines still share it: the kernel draws
 *  a segment no farther than 1e-9 from its plane. */
const COPLANAR_EPS = 0.5e-9
/** Ghost line color — matches the sketch preview ghost used by Move. */
const SKETCH_LINE_COLOR = 0x2266cc

export type Vec3 = [number, number, number]

/** The identity: a corner drag moves no drawing as a whole. */
const UNMOVED = [1, 0, 0, 0, 0, 1, 0, 0, 0, 0, 1, 0]

/** A drawing vertex picked up for a drag. */
export interface VertexGrab {
  /** The plane context the vertex was listed under (the draft's context). */
  ctx: string
  /** The vertex's position. */
  base: Vec3
  /** The drawn edges meeting `base`, captured at pick time: each one's
   *  listing key and its other endpoint. */
  incident: { key: string; other: Vec3 }[]
  /** Every incident edge is stored in a free sketch, so the point may leave
   *  its plane. */
  free: boolean
  /** The context's plane, point + unit normal. */
  plane: { point: Vec3; normal: Vec3 }
}

export function sameVertex(a: Vec3, b: Vec3): boolean {
  return Math.hypot(a[0] - b[0], a[1] - b[1], a[2] - b[2]) < VERTEX_EPSILON
}

/** Distance of `p` from `grab`'s plane (meters). */
function offPlane(grab: VertexGrab, p: Vec3): number {
  const { point, normal } = grab.plane
  return Math.abs((p[0] - point[0]) * normal[0] + (p[1] - point[1]) * normal[1] + (p[2] - point[2]) * normal[2])
}

/** A picked drawing vertex: its context, position, and whose it is (the
 *  Object holding the drawing, or the placement it is edited through). */
export interface VertexHit {
  ctx: string
  base: Vec3
  object: bigint | null
  instance: bigint | null
}

/**
 * The drawing vertex under `ray`, with the context it lives in. A free
 * sketch's vertex first (`pick_sketch_vertex` — ground sketches and any
 * plane), else the nearest vertex of the drawing on the face under the
 * cursor, within a pixel-sized world tolerance of the ray. A sketch point
 * hidden behind a solid yields to a point of the face that hides it. A
 * face's own corners are not in the listing, so they never pick. A face
 * seen through a placed component instance offers its drawing only with
 * `throughInstance`; a move of it changes every copy.
 */
export function pickDrawingVertex(
  scene: WasmScene,
  ray: Ray,
  editContext: EditContext,
  throughInstance = false,
): VertexHit | null {
  const pick = scene.pick_sketch_vertex(
    ray.origin[0], ray.origin[1], ray.origin[2],
    ray.direction[0], ray.direction[1], ray.direction[2],
    sketchPickRadius(),
  )
  const beyondSketches = (): VertexHit | null =>
    pickFaceVertex(scene, ray, VERTEX_PICK_FRACTION, throughInstance) ??
    (throughInstance ? pickInstanceVertex(scene, ray, editContext) : null)
  if (pick === undefined) return beyondSketches()

  let sketch: bigint
  let base: Vec3
  try {
    sketch = pick.sketch()
    base = [pick.x(), pick.y(), pick.z()]
  } finally {
    pick.free()
  }
  // A drawing outside the open group is shown dimmed and is not editable:
  // its points miss. (The drawing tools use the same kernel pick for their
  // alignment lines, so it cannot filter these itself.)
  if (isOutsideSession(scene, sketch)) {
    const visible = beyondSketches()
    if (visible !== null) return visible
    // A locked drawing is listed the same way. Its point is still returned
    // so the lock can answer; a locked hit is never picked up.
    const locked = { ctx: '', base, object: ownerOf(scene, sketch), instance: instanceOfSketch(scene, sketch, editContext) }
    return vertexLock(scene, locked) !== null && !isHidden(scene, ray, base) ? locked : null
  }
  if (isHidden(scene, ray, base)) {
    const visible = pickFaceVertex(scene, ray, SKETCH_POINT_CONE, throughInstance)
    if (visible !== null) return visible
  }
  const instance = instanceOfSketch(scene, sketch, editContext)
  const ctx = ctxOfSketchUnits(scene, sketch, instance)
  if (ctx === null) return null
  return { ctx, base, object: ownerOf(scene, sketch), instance }
}

/** The Object holding `sketch`, or null for a free drawing. */
function ownerOf(scene: WasmScene, sketch: bigint): bigint | null {
  if (typeof scene.sketch_owner_object !== 'function') return null
  return scene.sketch_owner_object(sketch) ?? null
}

/** The nearest drawing vertex on the face under the cursor, within
 *  `fraction` of the pick depth of the ray. */
function pickFaceVertex(
  scene: WasmScene,
  ray: Ray,
  fraction: number,
  throughInstance: boolean,
): VertexHit | null {
  const face = scene.pick_face(
    ray.origin[0], ray.origin[1], ray.origin[2],
    ray.direction[0], ray.direction[1], ray.direction[2],
  )
  if (face === undefined) return null
  let object: bigint, faceId: bigint, instance: bigint | undefined, depth: number
  try {
    object = face.object()
    faceId = face.face()
    instance = face.instance()
    depth = face.depth()
  } finally {
    face.free()
  }
  if (instance !== undefined && !throughInstance) return null
  const through = instance ?? null
  const ctx = ctxOfFace(scene, object, faceId, through)
  if (ctx === null) return null
  const pu = readPlaneUnits(scene as unknown as PlaneUnitsScene, ctx)
  if (pu === null) return null
  const tol = fraction * Math.max(depth, 0)
  const dir = ray.direction
  const dlen = Math.hypot(dir[0], dir[1], dir[2])
  if (!(dlen > 0)) return null
  let points: ArrayLike<number>[] = pu.units.flatMap((u) => u.edges.flatMap((e) => [e.a, e.b]))
  // The listing leaves out a locked component's drawing. Its points still
  // answer, so the lock can say so; a locked hit is never picked up.
  if (points.length === 0 && through !== null && lockHintForPick(scene, object, through, { shape: true }) !== null) {
    points = lockedPoints(scene, through, ctx)
  }
  let best: { d: number; p: Vec3 } | null = null
  for (const p of points) {
    // Distance from the vertex to the ray.
    const vx = p[0] - ray.origin[0], vy = p[1] - ray.origin[1], vz = p[2] - ray.origin[2]
    const t = Math.max(0, (vx * dir[0] + vy * dir[1] + vz * dir[2]) / (dlen * dlen))
    const d = Math.hypot(vx - dir[0] * t, vy - dir[1] * t, vz - dir[2] * t)
    if (d <= tol && (best === null || d < best.d)) best = { d, p: [p[0], p[1], p[2]] }
  }
  return best === null ? null : { ctx, base: best.p, object, instance: through }
}

/**
 * The drawn point of a placed component nearest `ray`, among the drawing that
 * lies on no face: a definition's sketches are not in the pick above, so they
 * are found by the pick of the lines each placement draws. A drawing inside a
 * component placed within the component has no drafting context and never
 * picks.
 */
function pickInstanceVertex(scene: WasmScene, ray: Ray, editContext: EditContext): VertexHit | null {
  // Inside a component its drawing is out in the world, picked as a sketch.
  if (editContext.kind === 'instance' || typeof scene.pick_instance_sketch_edge !== 'function') return null
  const radius = sketchPickRadius()
  const o = ray.origin
  const dir = unit([ray.direction[0], ray.direction[1], ray.direction[2]])
  if (dir === null) return null
  const hits = scene.pick_instance_sketch_edge(o[0], o[1], o[2], dir[0], dir[1], dir[2], radius)
  const drawn = new Map<string, { instance: bigint; sketch: bigint }>()
  try {
    const instances = hits.instances()
    const sketches = hits.sketches()
    for (let i = 0; i < hits.len(); i++) {
      drawn.set(`${instances[i]}:${sketches[i]}`, { instance: instances[i], sketch: sketches[i] })
    }
  } finally {
    hits.free()
  }
  const members = sessionMembers(scene)
  const near: { instance: bigint; sketch: bigint; p: Vec3; off: number }[] = []
  for (const { instance, sketch } of drawn.values()) {
    if (members !== null && !isInside(scene, instance, members)) continue
    const def = scene.instance_def(instance)
    const pose = scene.instance_pose(instance)
    if (def === undefined || pose === undefined) continue
    if (!Array.from(scene.component_member_sketches(def)).includes(sketch)) continue
    const lines = scene.sketch_lines(sketch)
    for (let i = 0; i + 2 < lines.length; i += 3) {
      const p = applyAffine3x4(pose, [lines[i], lines[i + 1], lines[i + 2]])
      const v = sub(p, [o[0], o[1], o[2]])
      const along = dot(v, dir)
      const off = Math.hypot(...sub(v, [dir[0] * along, dir[1] * along, dir[2] * along]))
      if (along > 0 && off <= (radius ?? SKETCH_POINT_CONE * along)) {
        near.push({ instance, sketch, p, off: radius === undefined ? off / along : off })
      }
    }
  }
  near.sort((a, b) => a.off - b.off)
  for (const { instance, sketch, p } of near) {
    if (isHidden(scene, ray, p)) continue
    const ctx = ctxOfSketchUnits(scene, sketch, instance)
    if (ctx === null) continue
    const object = ownerOf(scene, sketch)
    // The listed point is the exact one; the stored lines are single precision.
    const reach = LISTED_REACH * Math.max(1, Math.hypot(...p))
    for (const u of readPlaneUnits(scene as unknown as PlaneUnitsScene, ctx)?.units ?? []) {
      for (const e of u.edges) {
        for (const q of [e.a, e.b]) {
          if (Math.hypot(q[0] - p[0], q[1] - p[1], q[2] - p[2]) <= reach) {
            return { ctx, base: [q[0], q[1], q[2]], object, instance }
          }
        }
      }
    }
    // A locked component's drawing is not listed; its point still answers.
    const locked: VertexHit = { ctx, base: p, object, instance }
    if (vertexLock(scene, locked) !== null) return locked
  }
  return null
}

/** The open group's direct members, or null when none is being edited. */
function sessionMembers(scene: WasmScene): Set<string> | null {
  if (typeof scene.session_members !== 'function') return null
  const members = scene.session_members()
  return members === undefined ? null : new Set(members.map(nodeRefFromJs).map((n) => `${n.kind}:${n.id}`))
}

/** Whether `instance` or a group holding it is one of `members`. */
function isInside(scene: WasmScene, instance: bigint, members: Set<string>): boolean {
  if (members.has(`instance:${instance}`)) return true
  let group = scene.node_parent(2, instance)
  while (group !== undefined) {
    if (members.has(`group:${group}`)) return true
    group = scene.node_parent(1, group)
  }
  return false
}

/** The drawn points of `instance`'s component that lie on `ctx`'s plane, in
 *  world space. */
function lockedPoints(scene: WasmScene, instance: bigint, ctx: string): Vec3[] {
  const plane = planeOfCtx(ctx)
  const def = scene.instance_def(instance)
  const pose = scene.instance_pose(instance)
  if (plane === null || def === undefined || pose === undefined) return []
  const out: Vec3[] = []
  for (const sketch of Array.from(scene.component_member_sketches(def))) {
    const lines = scene.sketch_lines(sketch)
    for (let i = 0; i + 2 < lines.length; i += 3) {
      const p = applyAffine3x4(pose, [lines[i], lines[i + 1], lines[i + 2]])
      const off = dot(sub(p, [plane.point[0], plane.point[1], plane.point[2]]), [plane.normal[0], plane.normal[1], plane.normal[2]])
      if (Math.abs(off) <= IN_PLANE_EPS) out.push(p)
    }
  }
  return out
}

/** Whether a face stands between the eye and `point`. */
function isHidden(scene: WasmScene, ray: Ray, point: Vec3): boolean {
  const o = ray.origin
  const v = [point[0] - o[0], point[1] - o[1], point[2] - o[2]]
  const dist = Math.hypot(v[0], v[1], v[2])
  if (!(dist > 0)) return false
  const face = scene.pick_face(o[0], o[1], o[2], v[0] / dist, v[1] / dist, v[2] / dist)
  if (face === undefined) return false
  try {
    return face.depth() < dist - HIDDEN_DEPTH
  } finally {
    face.free()
  }
}

/** Whether `sketch` is listed only as drawing outside the open group. */
function isOutsideSession(scene: WasmScene, sketch: bigint): boolean {
  let outside = false
  for (const entry of readAllListings(scene)) {
    const listed =
      (typeof entry.sketch === 'number' && BigInt(entry.sketch) === sketch) ||
      parsePlaneUnits('', JSON.stringify(entry.units)).units.some((u) =>
        u.edges.some((e) => e.store.kind !== 'topology' && e.store.sketch === sketch))
    if (!listed) continue
    if (entry.context !== true) return false
    outside = true
  }
  return outside
}

/** The placement being edited, when `sketch` is part of its component. */
function instanceOfSketch(scene: WasmScene, sketch: bigint, context: EditContext): bigint | null {
  if (context.kind !== 'instance') return null
  const members = scene.component_member_sketches(context.component)
  return Array.from(members).includes(sketch) ? context.id : null
}

/** Why the picked point's drawing cannot change, or null when it can. */
export function vertexLock(scene: WasmScene, hit: VertexHit): LockHint | null {
  if (hit.instance !== null) {
    return hit.object === null
      ? lockHintFor(scene, { kind: 'instance', id: hit.instance }, { shape: true })
      : lockHintForPick(scene, hit.object, hit.instance, { shape: true })
  }
  return hit.object === null ? null : lockHintForPick(scene, hit.object, undefined, { shape: true })
}

function planeOfVertex(scene: WasmScene, ctx: string): { point: Vec3; normal: Vec3 } | null {
  const plane = planeOfCtxIn(scene, ctx)
  if (plane !== null) return plane
  // A detached shape inside a placed component: its plane posed to world.
  const of = sketchOfCtx(ctx)
  if (of === null || of.instance === null) return null
  const posed = ctxOfSketch(scene, of.sketch, of.instance)
  return posed === null ? null : planeOfCtx(posed)
}

/** `hit`, picked up for a drag, or null when its context has gone stale (a
 *  miss, never a silent ground fallback). */
export function grabVertex(scene: WasmScene, hit: VertexHit): VertexGrab | null {
  const pl = planeOfVertex(scene, hit.ctx)
  if (pl === null) return null
  const incident: VertexGrab['incident'] = []
  let free = true
  for (const u of readPlaneUnits(scene as unknown as PlaneUnitsScene, hit.ctx)?.units ?? []) {
    for (const e of u.edges) {
      const a: Vec3 = [e.a[0], e.a[1], e.a[2]]
      const b: Vec3 = [e.b[0], e.b[1], e.b[2]]
      const other = sameVertex(a, hit.base) ? b : sameVertex(b, hit.base) ? a : null
      if (other === null) continue
      incident.push({ key: e.key, other })
      if (e.store.kind !== 'free') free = false
    }
  }
  return {
    ctx: hit.ctx,
    base: hit.base,
    incident,
    free,
    plane: { point: [pl.point[0], pl.point[1], pl.point[2]], normal: [pl.normal[0], pl.normal[1], pl.normal[2]] },
  }
}

/** The drawing vertex under `ray` picked up for a drag, or null on a miss or
 *  on a locked drawing. */
export function grabDrawingVertex(scene: WasmScene, ray: Ray, editContext: EditContext): VertexGrab | null {
  const hit = pickDrawingVertex(scene, ray, editContext)
  return hit === null || vertexLock(scene, hit) !== null ? null : grabVertex(scene, hit)
}

/** `p`, on `grab`'s plane when it is within the making tolerance of it. */
function ontoPlane(grab: VertexGrab, p: Vec3): Vec3 {
  const { point, normal } = grab.plane
  const d = dot(sub(p, point), normal)
  if (Math.abs(d) <= COPLANAR_EPS || Math.abs(d) > IN_PLANE_EPS) return p
  return [p[0] - normal[0] * d, p[1] - normal[1] * d, p[2] - normal[2] * d]
}

/** Whether `grab` cannot go to `dest`: its lines are drawn on a solid's face
 *  and the point would leave that face's plane. */
export function cornerHeldToFace(grab: VertexGrab, dest: Vec3): boolean {
  return !grab.free && offPlane(grab, dest) > IN_PLANE_EPS
}

/**
 * The drag's ghost: one line segment per incident edge, from its captured
 * OTHER endpoint to `cursor`; a small crosshair at `cursor` when the vertex
 * has no incident edges.
 */
export function buildVertexGhost(grab: VertexGrab, cursor: Vec3): THREE.LineSegments {
  const pts: number[] = []
  if (grab.incident.length > 0) {
    for (const { other } of grab.incident) {
      pts.push(other[0], other[1], other[2], cursor[0], cursor[1], cursor[2])
    }
  } else {
    const h = 0.05
    pts.push(
      cursor[0] - h, cursor[1], cursor[2], cursor[0] + h, cursor[1], cursor[2],
      cursor[0], cursor[1] - h, cursor[2], cursor[0], cursor[1] + h, cursor[2],
      cursor[0], cursor[1], cursor[2] - h, cursor[0], cursor[1], cursor[2] + h,
    )
  }
  const geo = new THREE.BufferGeometry()
  geo.setAttribute('position', new THREE.BufferAttribute(new Float32Array(pts), 3))
  const mat = new THREE.LineBasicMaterial({ color: SKETCH_LINE_COLOR, depthTest: false })
  return new THREE.LineSegments(geo, mat)
}

export function disposeVertexGhost(ghost: THREE.LineSegments): void {
  ghost.geometry.dispose()
  if (ghost.material instanceof THREE.Material) ghost.material.dispose()
  ghost.parent?.remove(ghost)
}

/** Edit Vertex: move the grabbed vertex to `dest` in ONE draft on its context
 *  (one undo step). Throws the kernel's typed error when it refuses; the
 *  draft is cancelled then and the document is untouched. */
export function commitVertexMove(scene: WasmScene, grab: VertexGrab, dest: Vec3): void {
  const { base } = grab
  dest = ontoPlane(grab, dest)
  runDraft(scene, { kind: 'ctx', ctx: grab.ctx }, t`Move vertex`, (d) => {
    scene.draft_move_vertex(d, base[0], base[1], base[2], dest[0], dest[1], dest[2])
  })
}

const sub = (a: Vec3, b: Vec3): Vec3 => [a[0] - b[0], a[1] - b[1], a[2] - b[2]]
const dot = (a: Vec3, b: Vec3): number => a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
const cross = (a: Vec3, b: Vec3): Vec3 =>
  [a[1] * b[2] - a[2] * b[1], a[2] * b[0] - a[0] * b[2], a[0] * b[1] - a[1] * b[0]]
function unit(a: Vec3): Vec3 | null {
  const l = Math.hypot(a[0], a[1], a[2])
  return l > VERTEX_EPSILON ? [a[0] / l, a[1] / l, a[2] / l] : null
}

/** A plane through the line `a`-`b`, as near `like` as one can be. */
function planeAlong(a: Vec3, b: Vec3, like: Vec3): Vec3 {
  const d = unit(sub(b, a)) as Vec3
  const k = dot(like, d)
  const n = unit([like[0] - k * d[0], like[1] - k * d[1], like[2] - k * d[2]])
  // The line runs along `like`: any plane holding it will do.
  return n ?? (unit(cross(d, Math.abs(d[0]) < 0.9 ? [1, 0, 0] : [0, 1, 0])) as Vec3)
}

/** The planes the lines from `others` to `dest` are drawn on: one plane when
 *  it holds them all, so they stay joined; else one for each line. */
function planesFor(others: readonly Vec3[], dest: Vec3, like: Vec3): { normal: Vec3; others: Vec3[] }[] {
  const dirs = others.map((o) => sub(o, dest))
  let shared: Vec3 | null = null
  for (let i = 1; i < dirs.length && shared === null; i++) shared = unit(cross(dirs[0], dirs[i]))
  if (shared !== null) {
    const n = shared
    if (dirs.every((d) => Math.abs(dot(d, n)) <= COPLANAR_EPS)) return [{ normal: n, others: [...others] }]
  }
  return others.map((o) => ({ normal: planeAlong(dest, o, like), others: [o] }))
}

/**
 * Move: put the grabbed corner at `dest` as ONE undo step, the lines meeting
 * it following. On its plane it is one draft, which adapts where the drag
 * would otherwise refuse (`draft_stretch_vertex`). Off its plane (free
 * drawing only, see [`cornerHeldToFace`]) the lines there leave the shape
 * they were on and are drawn again, from their far ends to `dest`, on the
 * plane or planes that now hold them.
 */
export function commitCornerMove(scene: WasmScene, grab: VertexGrab, dest: Vec3): void {
  const { base, ctx } = grab
  const label = t`Move vertex`
  dest = ontoPlane(grab, dest)
  // A dimension ending on the corner follows it, in the same undo step.
  const carry = planDimensionCarry(scene, [], UNMOVED, [], () => [[base, dest]])
  if (offPlane(grab, dest) <= IN_PLANE_EPS) {
    inHistoryBracket(scene, label, () => {
      runDraft(scene, { kind: 'ctx', ctx }, label, (d) => {
        scene.draft_stretch_vertex(d, base[0], base[1], base[2], dest[0], dest[1], dest[2])
      })
      applyDimensionCarry(scene, carry, UNMOVED)
    }, carry.length > 0)
    return
  }
  const of = planeOfCtx(ctx)
  const others = grab.incident.map((e) => e.other).filter((o) => !sameVertex(o, dest))
  inHistoryBracket(scene, label, () => {
    runDraft(scene, { kind: 'ctx', ctx }, label, (d) => {
      scene.draft_remove_edges(d, keysToArray(grab.incident.map((e) => e.key)))
    })
    for (const group of planesFor(others, dest, grab.plane.normal)) {
      const plane = drawPlaneThrough(dest, group.normal)
      if (plane === null) continue
      // A detached shape's own context has no plane string.
      const detached = of === null ? { detached: true as const } : {}
      runDraft(scene, { kind: 'plane', plane, instance: of?.instance ?? null, ...detached }, label, (d) => {
        for (const o of group.others) {
          scene.draft_add_segment(d, o[0], o[1], o[2], dest[0], dest[1], dest[2]).free()
        }
      })
    }
    applyDimensionCarry(scene, carry, UNMOVED)
  })
}
