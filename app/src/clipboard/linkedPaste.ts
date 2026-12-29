/**
 * Linked paste — a paste into the same document that makes a placement of
 * the copied thing's set instead of an independent copy.
 *
 * Copy records where the bytes came from (`LinkSource`). A paste links only
 * while the document and window still match and every copied node is still a
 * live node; after a delete (Cut) or a different document it is the ordinary
 * independent paste. So it is when a copied Object or group changed in a way
 * that hides how it was turned (see `moveBackBetween`). A loose Object or Group is wrapped as a set first; an
 * Instance simply gets another placement of its own shape.
 */

import { t } from '@lingui/core/macro'
import type { Scene as WasmScene } from '../wasm/loader'
import type { LinkNode, LinkPart, LinkSource } from './modelClipboard'
import type { LibraryInsertResult } from '../tools/LibraryPlaceTool'
import { inHistoryBracket } from '../tools/transformSelection'
import { composeAffine } from '../tools/transformMath'
import { applyAffine3x4, invertAffine3x4 } from '../viewport/geoHelpers'
import { moveBackBetween, pairedPoints } from './shapeMove'

type PasteScene = Pick<
  WasmScene,
  | 'ensure_document_id'
  | 'extract_clipboard'
  | 'extract_item_placement'
  | 'node_is_live'
  | 'wrap_linked'
  | 'instance_def'
  | 'instance_pose'
  | 'place_instance'
  | 'instance_appearance_material'
  | 'set_instance_material'
  | 'instance_name'
  | 'set_node_name'
  | 'copy_node_data'
  | 'can_wrap_linked'
  | 'object_bounds'
  | 'object_mesh'
  | 'object_sharp_edges'
  | 'edge_endpoints'
  | 'edge_faces'
  | 'face_boundary'
  | 'pick_face_geometry'
  | 'pick_solid_edge'
  | 'snap'
  | 'history_generation'
  | 'document_epoch'
  | 'group_members'
  | 'instance_expanded_members'
  | 'instance_expanded_local_poses'
  | 'node_locked'
  | 'node_parent'
  | 'reparent_nodes'
  | 'history_bracket_open'
  | 'history_bracket_commit'
  | 'history_bracket_abort'
>

const KIND_NUMBER = { object: 0, group: 1, instance: 2 } as const
const IDENTITY = [1, 0, 0, 0, 0, 1, 0, 0, 0, 0, 1, 0]
/** `instance_appearance_material`'s answer when the copy needs no material. */
const NO_MATERIAL = 0xffff_ffff_ffff_ffffn

/**
 * The copied nodes a paste can link to right now, or null when it cannot:
 * the same document (and load of it), the same window, and every node still
 * live. After a linked paste wrapped the loose source the placement stands
 * for it, but undoing that paste unwraps it again, so both spellings are
 * tried.
 */
export function resolveLinkSource(
  scene: PasteScene,
  source: LinkSource | null,
  nonce: string,
  generation: number,
): LinkSource['nodes'] | null {
  if (source === null || source.nodes.length === 0) return null
  if (source.nonce !== nonce || source.generation !== generation) return null
  if (scene.ensure_document_id() !== source.documentId) return null
  const live = (nodes: LinkSource['nodes']): boolean =>
    nodes.length > 0 && nodes.every((n) => scene.node_is_live(KIND_NUMBER[n.kind], n.id))
  if (live(source.nodes)) return source.nodes
  if (source.repointed !== undefined && live(source.repointed)) return source.repointed
  return null
}

/** Whether the kernel would link these nodes right now. An instance takes
 *  another placement; an Object or Group has to be wrapped first, which a
 *  lock on what holds it, or an open group it is outside of, rules out. */
function canWrap(scene: PasteScene, nodes: LinkSource['nodes']): boolean {
  return nodes.every((n) => n.kind === 'instance' || scene.can_wrap_linked(KIND_NUMBER[n.kind], n.id))
}

/** Whether a paste of these nodes can be linked right now: the kernel would
 *  link them, and each can still be put back where it was copied from. */
export function canLinkNow(scene: PasteScene, nodes: LinkSource['nodes']): boolean {
  return canWrap(scene, nodes) && nodes.every((n) => n.marks === undefined || moveBack(scene, n) !== null)
}

type V3 = [number, number, number]

/** The drawn edges of a solid as end pairs, in no order that means anything:
 *  creasing an edge moves it from one line buffer to another, and other edits
 *  renumber them. A Smooth object draws its cage. */
function drawnEdges(mesh: ReturnType<PasteScene['object_mesh']>): [V3, V3][] {
  const pairs = (lines: Float32Array): [V3, V3][] =>
    Array.from({ length: Math.floor(lines.length / 6) }, (_, i) => [
      [lines[6 * i], lines[6 * i + 1], lines[6 * i + 2]],
      [lines[6 * i + 3], lines[6 * i + 4], lines[6 * i + 5]],
    ])
  const cage = mesh.cage_edge_positions()
  if (cage.length > 0) return pairs(cage)
  return [mesh.edge_positions(), mesh.tangent_edge_positions(), mesh.soft_edge_positions()].flatMap(pairs)
}

/** The corners of a solid's drawn triangles (not of its painted backs). */
function drawnTriangles(mesh: ReturnType<PasteScene['object_mesh']>): V3[][] {
  const positions = mesh.positions()
  const indices = mesh.indices()
  const corner = (v: number): V3 => [positions[3 * v], positions[3 * v + 1], positions[3 * v + 2]]
  const out: V3[][] = []
  const [starts, counts, backs] = [mesh.group_starts(), mesh.group_counts(), mesh.group_backs()]
  starts.forEach((start, group) => {
    if (backs[group] !== 0) return
    for (let i = start; i + 2 < start + counts[group]; i += 3) {
      out.push([corner(indices[i]), corner(indices[i + 1]), corner(indices[i + 2])])
    }
  })
  return out
}

const minus = (a: V3, b: V3): V3 => [a[0] - b[0], a[1] - b[1], a[2] - b[2]]
const dot3 = (a: V3, b: V3): number => a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
const across = (u: V3, v: V3): V3 => [u[1] * v[2] - u[2] * v[1], u[2] * v[0] - u[0] * v[2], u[0] * v[1] - u[1] * v[0]]

/** At most `most` of `list`, spread over the whole of it. */
const spread = <T>(list: ArrayLike<T>, most: number): T[] =>
  Array.from({ length: Math.min(list.length, most) }, (_, i) => list[Math.floor((i * list.length) / Math.min(list.length, most))])

/** The middle of the area inside a face's outline: the same point of the face
 *  however it is moved or stretched, and whichever corners are cut into it. */
function middleOfArea(ring: ArrayLike<number>): V3 | undefined {
  const at = (i: number): V3 => [ring[3 * i], ring[3 * i + 1], ring[3 * i + 2]]
  const first = at(0)
  const fan = Array.from({ length: Math.max(0, ring.length / 3 - 2) }, (_, i) => {
    const [u, v] = [minus(at(i + 1), first), minus(at(i + 2), first)]
    return { area: across(u, v), middle: [0, 1, 2].map((k) => (u[k] + v[k]) / 3) }
  })
  const sum = [0, 1, 2].map((k) => fan.reduce((n, f) => n + f.area[k], 0))
  const square = sum[0] ** 2 + sum[1] ** 2 + sum[2] ** 2
  if (!(square > 0)) return undefined
  const share = fan.map((f) => (f.area[0] * sum[0] + f.area[1] * sum[1] + f.area[2] * sum[2]) / square)
  return [0, 1, 2].map((k) => first[k] + fan.reduce((n, f, i) => n + share[i] * f.middle[k], 0)) as V3
}

/** Where a recorded part stands now; `undefined` when it is gone. */
function partNow(scene: PasteScene, part: Omit<LinkPart, 'at'>): V3 | undefined {
  try {
    if (part.kind === 'instance') {
      const pose = scene.instance_pose(part.owner)
      return pose === undefined ? undefined : applyAffine3x4(pose, part.local!)
    }
    if (part.kind === 'face') return middleOfArea(scene.face_boundary(part.owner, part.id!))
    const e = scene.edge_endpoints(part.owner, part.id!)
    return e === undefined ? undefined : [(e[0] + e[3]) / 2, (e[1] + e[4]) / 2, (e[2] + e[5]) / 2]
  } catch {
    return undefined
  }
}

/** Parts of a solid recorded at most, of each kind: enough to tell a move
 *  after most of them changed, few enough for a dense scan. */
const MOST_PARTS = 64

/**
 * Edges and faces of an Object by their handles, which the kernel never gives
 * to another edge: a handle keeps to its edge through moves, mirrors, paint,
 * creases, pushes and undo, and dies when the edge is cut.
 */
function partsOf(scene: PasteScene, object: bigint): LinkPart[] {
  const edges = new Set(spread(scene.object_sharp_edges(object), MOST_PARTS))
  const faces = new Set([...edges].flatMap((e) => [...scene.edge_faces(object, e)]).slice(0, MOST_PARTS))
  // A solid with soft or open edges lists few or none: point at its drawn
  // triangles, each from just outside its middle and its sides.
  if (edges.size < 12) {
    const mesh = scene.object_mesh(object)
    let triangles: V3[][]
    try {
      triangles = spread(drawnTriangles(mesh), MOST_PARTS)
    } finally {
      mesh.free()
    }
    for (const [a, b, c] of triangles) {
      const n = across(minus(b, a), minus(c, a))
      const length = Math.hypot(...n)
      if (!(length > 0)) continue
      const d = n.map((v) => -v / length)
      const middle = [0, 1, 2].map((k) => (a[k] + b[k] + c[k]) / 3)
      const off = Math.max(1e-4, 4e-6 * Math.max(...middle.map(Math.abs)))
      const from = (p: number[]): V3 => [p[0] - off * d[0], p[1] - off * d[1], p[2] - off * d[2]]
      const eye = from(middle)
      const face = scene.pick_face_geometry(eye[0], eye[1], eye[2], d[0], d[1], d[2])
      if (face !== undefined && face.object() === object && face.instance() === undefined) faces.add(face.face())
      face?.free()
      for (const [p, q] of [[a, b], [b, c], [c, a]]) {
        const side = [0, 1, 2].map((k) => 0.45 * (p[k] + q[k]) + 0.1 * middle[k])
        const at = from(side)
        const reach = 0.12 * Math.hypot(...middle.map((v, k) => v - (p[k] + q[k]) / 2))
        const edge = scene.pick_solid_edge(at[0], at[1], at[2], d[0], d[1], d[2], reach)
        if (edge !== undefined && edge.object() === object && edge.instance() === undefined) edges.add(edge.edge())
        edge?.free()
        if (edge !== undefined) continue
        // That pick passes over an open edge; the snap names it. Off the
        // middle, where a longer edge's own corner or middle would not do.
        const on = from([0, 1, 2].map((k) => 0.6 * p[k] + 0.4 * q[k]))
        const snap = scene.snap(...on, d[0], d[1], d[2], reach / 10, null, null, null, true, true, null, null, true)
        const id = snap?.element()
        if (snap?.object() === object && snap.instance() === undefined && snap.element_kind() === 'edge' && id !== undefined) edges.add(id)
        snap?.free()
      }
    }
  }
  return [
    ...[...edges].map((id) => ({ kind: 'edge' as const, owner: object, id })),
    ...[...faces].map((id) => ({ kind: 'face' as const, owner: object, id })),
  ].flatMap((part) => {
    const at = partNow(scene, part)
    return at === undefined ? [] : [{ ...part, at }]
  })
}

/** The way triangles that look along `front` look once `pose` has placed them
 *  (their area times their normal; a mirror keeps the front the front). */
function placedFront(front: V3, pose: ArrayLike<number>): V3 {
  const [x, y, z]: V3[] = [0, 4, 8].map((r) => [pose[r], pose[r + 1], pose[r + 2]])
  const rows = [across(y, z), across(z, x), across(x, y)]
  const sign = dot3(x, rows[0]) < 0 ? -1 : 1
  return rows.map((row) => sign * dot3(row, front)) as V3
}

/** The way what is inside a component looks on the whole, in the component's
 *  own coordinates. */
function frontInside(scene: PasteScene, instance: bigint): V3 {
  const front: V3 = [0, 0, 0]
  const locals = scene.instance_expanded_local_poses(instance)
  scene.instance_expanded_members(instance).forEach((o, i) => {
    const own: V3 = [0, 0, 0]
    const mesh = scene.object_mesh(o)
    try {
      for (const [a, b, c] of drawnTriangles(mesh)) across(minus(b, a), minus(c, a)).forEach((v, k) => (own[k] += v))
    } finally {
      mesh.free()
    }
    placedFront(own, locals.slice(12 * i, 12 * i + 12)).forEach((v, k) => (front[k] += v))
  })
  return front
}

/** The corners of a component's box as parts of its placement: the placement
 *  has a pose of its own, whatever becomes of what is inside. */
function placementParts(scene: PasteScene, instance: bigint): LinkPart[] {
  const lo = [Infinity, Infinity, Infinity]
  const hi = [-Infinity, -Infinity, -Infinity]
  const locals = scene.instance_expanded_local_poses(instance)
  scene.instance_expanded_members(instance).forEach((o, i) => {
    const b = scene.object_bounds(o, locals.slice(12 * i, 12 * i + 12))
    for (let k = 0; k < 3; k++) {
      lo[k] = Math.min(lo[k], b[k])
      hi[k] = Math.max(hi[k], b[k + 3])
    }
  })
  if (!Number.isFinite(lo[0])) return []
  const front = frontInside(scene, instance)
  return Array.from({ length: 8 }, (_, i) => [0, 1, 2].map((k) => ((i >> k) & 1 ? hi[k] : lo[k])) as V3).flatMap((local) => {
    const part = { kind: 'instance' as const, owner: instance, local, front }
    const at = partNow(scene, part)
    return at === undefined ? [] : [{ ...part, at }]
  })
}

/** The parts Copy records of an Object or group (see `LinkNode.parts`). */
function recordParts(scene: PasteScene, node: LinkNode): LinkPart[] {
  const walk = (kind: string, id: bigint): LinkPart[] => {
    if (kind === 'object') return partsOf(scene, id)
    if (kind === 'instance') return placementParts(scene, id)
    return scene.group_members(id).flatMap((m) => walk(m.kind, m.id))
  }
  try {
    return walk(node.kind, node.id)
  } catch {
    return []
  }
}

/** What Copy records of an Object or group, in the world: the middle of every
 *  drawn edge of its solids and the recorded corners (`parts`) of its
 *  components' placements, so that an edit inside a component, which reaches
 *  the copies, changes nothing here; the way its faces look on the whole (nothing
 *  much for a closed solid), and (asked for) the unit directions of its edges
 *  and faces. `undefined` when they cannot be read. */
function readShape(
  scene: PasteScene,
  node: LinkNode,
  wantAxes: boolean,
  parts: readonly LinkPart[],
): { marks: number[]; axes: number[]; facing: V3 } | undefined {
  const marks: number[] = []
  const facing: V3 = [0, 0, 0]
  const axes = new Map<string, V3>()
  const addAxis = (x: number, y: number, z: number) => {
    const length = Math.hypot(x, y, z)
    if (!(length > 1e-9)) return
    // One sign for a direction and its opposite.
    const lead = [x, y, z].find((v) => Math.abs(v) > 1e-3 * length) ?? x
    const s = (lead < 0 ? -1 : 1) / length
    const axis: V3 = [x * s, y * s, z * s]
    axes.set(String(axis.map((v) => Math.round(v * 1e3))), axis)
  }
  const add = (object: bigint, poses: number[][]) => {
    const place = (p: V3): V3 => poses.reduce<V3>((v, pose) => applyAffine3x4(pose, v), p)
    const mesh = scene.object_mesh(object)
    try {
      for (const edge of drawnEdges(mesh)) {
        const [a, b] = edge.map(place)
        if (poses.length === 0) marks.push((a[0] + b[0]) / 2, (a[1] + b[1]) / 2, (a[2] + b[2]) / 2)
        if (wantAxes) addAxis(b[0] - a[0], b[1] - a[1], b[2] - a[2])
      }
      // A cage's own faces are not in the mesh, which draws the smooth ones.
      const cage = mesh.cage_edge_positions().length > 0
      for (const triangle of drawnTriangles(mesh)) {
        const [a, b, c] = triangle.map(place)
        const n = across(minus(b, a), minus(c, a))
        if (poses.length === 0) for (let k = 0; k < 3; k++) facing[k] += n[k]
        if (wantAxes && !cage) addAxis(...n)
      }
    } finally {
      mesh.free()
    }
  }
  const walk = (kind: string, id: bigint) => {
    if (kind === 'object') add(id, [])
    else if (kind === 'group') for (const m of scene.group_members(id)) walk(m.kind, m.id)
    else {
      const pose = scene.instance_pose(id)
      if (pose === undefined) return
      const recorded = parts.filter((p) => p.kind === 'instance' && p.owner === id)
      // One that joined the group since Copy counts too: it is another group.
      const corners = recorded.length > 0 ? recorded : placementParts(scene, id)
      for (const corner of corners) marks.push(...applyAffine3x4(pose, corner.local!))
      if (corners.length > 0) placedFront(corners[0].front!, pose).forEach((v, k) => (facing[k] += v))
      if (!wantAxes) return
      // Parts of components inside the component sit by their own poses too.
      const locals = scene.instance_expanded_local_poses(id)
      scene.instance_expanded_members(id).forEach((o, i) => {
        add(o, [Array.from(locals.slice(12 * i, 12 * i + 12)), Array.from(pose)])
      })
    }
  }
  try {
    walk(node.kind, node.id)
  } catch {
    return undefined
  }
  return { marks, axes: [...axes.values()].flat(), facing }
}

/** The bottom center of an Object's or Group's solids, in the world; `null`
 *  when it holds none. */
function bottomCenter(scene: PasteScene, node: LinkNode): [number, number, number] | null {
  const lo = [Infinity, Infinity, Infinity]
  const hi = [-Infinity, -Infinity, -Infinity]
  const add = (b: ArrayLike<number>) => {
    for (let i = 0; i < 3; i++) {
      lo[i] = Math.min(lo[i], b[i])
      hi[i] = Math.max(hi[i], b[i + 3])
    }
  }
  const walk = (kind: string, id: bigint) => {
    if (kind === 'object') add(scene.object_bounds(id))
    else if (kind === 'group') for (const m of scene.group_members(id)) walk(m.kind, m.id)
    else {
      const pose = scene.instance_pose(id)
      if (pose === undefined) return
      for (const o of scene.instance_expanded_members(id)) add(scene.object_bounds(o, pose))
    }
  }
  walk(node.kind, node.id)
  return Number.isFinite(lo[0]) ? [(lo[0] + hi[0]) / 2, (lo[1] + hi[1]) / 2, lo[2]] : null
}

/** Where `node` stands now, in `LinkNode.at`'s terms. */
function whereNow(scene: PasteScene, node: LinkNode): number[] | undefined {
  if (node.kind === 'instance') {
    const pose = scene.instance_pose(node.id)
    return pose === undefined ? undefined : Array.from(pose)
  }
  const c = bottomCenter(scene, node)
  return c === null ? undefined : [1, 0, 0, c[0], 0, 1, 0, c[1], 0, 0, 1, c[2]]
}

/** `nodes` with where each one stands, for Copy to record. */
export function recordLinkNodes(scene: PasteScene, nodes: LinkSource['nodes']): LinkSource['nodes'] {
  return nodes.map((n) => {
    const parts = n.kind === 'instance' ? undefined : recordParts(scene, n)
    const shape = parts === undefined ? undefined : readShape(scene, n, true, parts)
    return { ...n, at: whereNow(scene, n), marks: shape?.marks, axes: shape?.axes, facing: shape?.facing, parts }
  })
}

/** The last move back found for a recorded node, and the document state it
 *  was found in: one paste asks several times, and each answer reads every
 *  solid of the node. */
const movesBack = new WeakMap<LinkNode, { scene: PasteScene; state: string; move: Affine12 | null }>()

/** `moveBack`, read again only after the document changed. */
function moveBack(scene: PasteScene, node: LinkNode): Affine12 | null {
  if (typeof scene.history_generation !== 'function' || typeof scene.document_epoch !== 'function') {
    return findMoveBack(scene, node)
  }
  const state = `${scene.document_epoch()}:${scene.history_generation()}`
  const last = movesBack.get(node)
  if (last !== undefined && last.scene === scene && last.state === state) return last.move
  const move = findMoveBack(scene, node)
  movesBack.set(node, { scene, state, move })
  return move
}

/** The move that takes `node` as it stands back to where it stood at Copy;
 *  `null` when that is not known, or no move does it. */
function findMoveBack(scene: PasteScene, node: LinkNode): Affine12 | null {
  if (node.marks !== undefined) {
    const shape = readShape(scene, node, false, node.parts ?? [])
    if (shape === undefined) return null
    const parts = (node.parts ?? []).flatMap((part) => {
      const now = partNow(scene, part)
      return now === undefined ? [] : [{ kind: part.kind, then: part.at, now }]
    })
    // Undoing a merge can hand a face's handle to its other half; an edge's
    // it never does. So the faces are asked only when the edges fall short.
    const marks =
      pairedPoints(shape.marks, node.marks, parts.filter((p) => p.kind !== 'face')) ??
      pairedPoints(shape.marks, node.marks, parts)
    const facing = node.facing && { now: shape.facing, then: node.facing }
    if (marks !== null) return moveBackBetween(marks, node.marks, node.axes, facing)
    // Nothing could be told apart at Copy: linked only while the shape reads
    // exactly as it did.
    const still = node.parts === undefined || node.parts.length < 3
    return still && near(shape.marks, node.marks) && shape.marks.length === node.marks.length ? asAffine(IDENTITY) : null
  }
  const now = node.at === undefined ? undefined : whereNow(scene, node)
  const undo = now === undefined ? null : invertAffine3x4(now)
  return node.at === undefined || undo === null ? null : asAffine(composeAffine(asAffine(undo), asAffine(node.at)))
}

const near = (a: ArrayLike<number>, b: ArrayLike<number>): boolean =>
  Array.from(a).every((v, i) => Math.abs(v - b[i]) < 1e-9)

/** What the ghost of a linked paste shows, in the item coordinates the click
 *  places (`orientation` is the item's frame at Copy). One part when nothing
 *  has moved since Copy; otherwise one per node, each put back where it was
 *  copied from. `null` when the nodes cannot be read. */
export function linkedGhostParts(
  scene: PasteScene,
  nodes: LinkSource['nodes'],
  copyAffine: readonly number[] | null,
  nonce: string,
): { bytes: Uint8Array; move: number[] | null }[] | null {
  const whole = linkedPastePreview(scene, nodes, nonce)
  if (whole === null) return null
  const still = nodes.every((n) => {
    const moved = n.at === undefined ? undefined : moveBack(scene, n)
    return n.at === undefined || (moved !== null && near(moved!, IDENTITY))
  })
  const back = copyAffine === null ? null : invertAffine3x4(Array.from(copyAffine))
  if (back === null || (still && near(whole.placement, copyAffine!))) return [{ bytes: whole.bytes, move: null }]
  const parts: { bytes: Uint8Array; move: number[] }[] = []
  for (const node of nodes) {
    const one = linkedPastePreview(scene, [node], nonce)
    const moved = moveBack(scene, node)
    if (one === null || moved === null) return null
    parts.push({ bytes: one.bytes, move: Array.from(composeAffine(composeAffine(asAffine(one.placement), moved), asAffine(back))) })
  }
  return parts
}

/** The line said after a paste that was to be linked and could not be. */
export const originalGoneNotice = (): string => t`Pasted as an independent copy: the original is gone.`
export const cannotLinkNotice = (): string =>
  t`Pasted as an independent copy: the original can't be linked right now.`

/** Whether a paste may link (see `resolveLinkSource`). */
export function canPasteLinked(
  scene: PasteScene,
  source: LinkSource | null,
  nonce: string,
  generation: number,
): boolean {
  return resolveLinkSource(scene, source, nonce, generation) !== null
}

/** Whether Paste linked has something to do: the originals are live (see
 *  `resolveLinkSource`) and can be linked (see `canLinkNow`). */
export function canPasteLinkedNow(
  scene: PasteScene,
  source: LinkSource | null,
  nonce: string,
  generation: number,
): boolean {
  const nodes = resolveLinkSource(scene, source, nonce, generation)
  // The kernel's answer only: this is asked after every change, and reading
  // the copied shapes again would be too dear. A paste of a changed shape
  // says it came out independent.
  return nodes !== null && canWrap(scene, nodes)
}

type Affine12 = [number, number, number, number, number, number, number, number, number, number, number, number]

function asAffine(a: ArrayLike<number>): Affine12 {
  return Array.from(a) as Affine12
}

/**
 * Place linked copies of the copied nodes. `pasteAffine` is the affine the
 * independent paste would have passed to `insert_item` (item to world), and
 * `copyAffine` the placement at copy time, so every copy moves by
 * `pasteAffine · copyAffine⁻¹` from where its source stood at Copy
 * (`LinkNode.at`): a paste is what was copied, even when the source was moved
 * or turned since. Without that record the copy moves from where the source
 * sits now. One undo step. Returns the new placements and the
 * sources that were wrapped, so the caller can keep the clipboard pointing at
 * live nodes. Each copy looks like its source placement: it takes the
 * source's own material unless the set's shared solid has a base, which
 * already shows on the copy.
 */
export function pasteLinked(
  scene: PasteScene,
  nodes: LinkSource['nodes'],
  copyAffine: readonly number[] | null,
  pasteAffine: ArrayLike<number>,
): { result: LibraryInsertResult; sources: LinkSource['nodes'] } {
  const recorded = copyAffine !== null && nodes.every((n) => n.at !== undefined)
  // Never paste turned or reshaped in silence.
  if (nodes.some((n) => n.marks !== undefined && moveBack(scene, n) === null)) {
    throw new Error('the copied shape can no longer be linked')
  }
  const live = recorded
    ? undefined
    : scene.extract_item_placement(
        Uint8Array.from(nodes.map((n) => KIND_NUMBER[n.kind])),
        BigUint64Array.from(nodes.map((n) => n.id)),
      )
  const back = invertAffine3x4(live !== undefined ? Array.from(live) : [...(copyAffine ?? IDENTITY)])
  if (back === null) throw new Error('Singular: the copied position cannot be inverted')
  const delta = composeAffine(asAffine(back), asAffine(pasteAffine))
  return inHistoryBracket(scene as WasmScene, t`Paste`, () => {
    const ids: bigint[] = []
    const sources: LinkSource['nodes'] = []
    // The copy takes the source placement's own material, as a plain paste
    // does: a wrap moved a painted Object's color onto its placement. A
    // source whose own material is covered by the shared solid's base
    // lends none: the copy shows that base already, and painting it would
    // move the base off the set and show the hidden material instead.
    const place = (from: bigint, def: bigint, pose: ArrayLike<number>): bigint => {
      const id = scene.place_instance(def, Float64Array.from(pose))
      const material = scene.instance_appearance_material(from)
      if (material !== NO_MATERIAL) scene.set_instance_material(id, material)
      return id
    }
    // Read before anything is wrapped.
    const moves = nodes.map((n) => (recorded ? moveBack(scene, n) : null))
    for (const [i, node] of nodes.entries()) {
      const moved = moves[i]
      if (node.kind === 'instance') {
        const def = scene.instance_def(node.id)
        const pose = scene.instance_pose(node.id)
        if (def === undefined || pose === undefined) throw new Error('UnknownInstance: the copied component is gone')
        const from = moved === null ? asAffine(pose) : asAffine(node.at!)
        ids.push(place(node.id, def, composeAffine(from, delta)))
        sources.push(node)
      } else {
        const wrapped = scene.wrap_linked(KIND_NUMBER[node.kind], node.id)
        const def = scene.instance_def(wrapped)
        if (def === undefined) throw new Error('UnknownInstance: the set was not created')
        ids.push(place(wrapped, def, moved === null ? delta : composeAffine(moved, delta)))
        // The set's placement sits at identity, so where it stood at Copy is
        // the move back itself.
        sources.push(moved === null ? { kind: 'instance', id: wrapped } : { kind: 'instance', id: wrapped, at: moved })
      }
    }
    return {
      result: {
        rootKinds: ids.map(() => 2),
        rootIds: ids,
        definitionsReused: 0,
        worldSketchesSkipped: 0,
        annotationsSkipped: 0,
        // A linked paste places nodes only; a copy that carries drawing
        // never links (App.tsx's doCopy), so there is none to draw.
        drawn: [],
      },
      sources,
    }
  })
}

/**
 * `pasteLinked`, with each copy also taking its source placement's own name,
 * tags and plugin data, as Move with the copy modifier does. All one undo step.
 *
 * A placement of a locked component cannot be renamed or tagged, not even a
 * new one, so its copy goes without.
 */
export function pasteLinkedCopies(
  scene: PasteScene,
  nodes: LinkSource['nodes'],
  copyAffine: readonly number[] | null,
  pasteAffine: ArrayLike<number>,
): { result: LibraryInsertResult; sources: LinkSource['nodes'] } {
  return inHistoryBracket(scene as WasmScene, t`Paste`, () => {
    const pasted = pasteLinked(scene, nodes, copyAffine, pasteAffine)
    pasted.sources.forEach((source, i) => {
      const copy = pasted.result.rootIds[i]
      if (scene.node_locked(KIND_NUMBER.instance, copy)) return
      copyNameAndData(scene, source.id, copy)
    })
    return pasted
  })
}

function copyNameAndData(scene: PasteScene, from: bigint, to: bigint): void {
  const name = scene.instance_name(from)
  if (name !== undefined) scene.set_node_name(KIND_NUMBER.instance, to, name)
  // Tags and plugin data, each tag path in its own segments.
  scene.copy_node_data(KIND_NUMBER.instance, from, KIND_NUMBER.instance, to)
}

/**
 * Object ▸ Place Copy: another placement of `from`'s component, `offset`
 * meters along X and Y from it, turned the same way and with its material,
 * name, tags and group. One undo step. `null` when `from` is gone.
 *
 * A locked component's placement cannot be painted, renamed, tagged or
 * moved, so its copy is placed bare at the top level; a locked group takes
 * no new member, so the copy stays outside it.
 */
export function placeCopyBeside(scene: PasteScene, from: bigint, offset: number): bigint | null {
  const def = scene.instance_def(from)
  const pose = scene.instance_pose(from)
  if (def === undefined || pose === undefined) return null
  pose[3] += offset
  pose[7] += offset
  return inHistoryBracket(scene as WasmScene, t`Place Copy`, () => {
    const copy = scene.place_instance(def, pose)
    if (scene.node_locked(KIND_NUMBER.instance, copy)) return copy
    const material = scene.instance_appearance_material(from)
    if (material !== NO_MATERIAL) scene.set_instance_material(copy, material)
    copyNameAndData(scene, from, copy)
    const group = scene.node_parent(KIND_NUMBER.instance, from)
    if (group !== undefined && !scene.node_locked(KIND_NUMBER.group, group)) {
      try {
        scene.reparent_nodes(Uint8Array.of(KIND_NUMBER.instance), BigUint64Array.of(copy), group)
      } catch {
        // A lock higher up refuses the move before changing anything; the
        // copy is placed all the same.
      }
    }
    return copy
  })
}

/**
 * What a linked paste of `nodes` would place right now, for the ghost: a
 * fresh copy of the live nodes, and where that copy sits in the document.
 * The copy-time bytes would show the shape as it was at Copy. `null` when
 * the nodes cannot be read (inside an open component).
 */
export function linkedPastePreview(
  scene: PasteScene,
  nodes: LinkSource['nodes'],
  nonce: string,
): { bytes: Uint8Array; placement: number[] } | null {
  const kinds = Uint8Array.from(nodes.map((n) => KIND_NUMBER[n.kind]))
  const ids = BigUint64Array.from(nodes.map((n) => n.id))
  try {
    const placement = scene.extract_item_placement(kinds, ids)
    if (placement === undefined) return null
    return { bytes: scene.extract_clipboard(kinds, ids, '[]', nonce), placement: Array.from(placement) }
  } catch {
    return null
  }
}

export type PasteMode = 'default' | 'independent' | 'linked'

/** What a paste should do, decided before anything is placed. */
export type PastePlan =
  /** Place linked copies of these live nodes. */
  | { kind: 'linked'; nodes: LinkSource['nodes'] }
  /** Asked for a link and none is possible: say so, paste nothing. */
  | { kind: 'refuse' }
  /** An ordinary paste. `origin` is what `insert_item` links component
   *  definitions back with: the window's token when links are wanted, none
   *  when the paste must stand on its own. */
  | { kind: 'plain'; origin: string | undefined }

/**
 * The origin an independent paste passes to the kernel. No copy carries it,
 * so nothing links; the insert still counts as a clipboard paste, which is
 * what draws the copied drawing (an insert without an origin is a Library
 * insert and skips it).
 */
export function independentPasteOrigin(nonce: string): string {
  return `${nonce}:independent`
}

export function planPaste(
  mode: PasteMode,
  preferLinked: boolean,
  resolved: LinkSource['nodes'] | null,
  nonce: string,
): PastePlan {
  const wantLinked = mode === 'linked' || (mode === 'default' && preferLinked)
  if (wantLinked && resolved !== null) return { kind: 'linked', nodes: resolved }
  if (mode === 'linked') return { kind: 'refuse' }
  return { kind: 'plain', origin: wantLinked ? nonce : undefined }
}
