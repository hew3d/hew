/**
 * What a paint or a shape edit reached: the read-only questions behind the
 * linked-copy notices (useLinkedCopyNotices.ts). "Copies" are the
 * placements of one definition: a linked set, or a component.
 */

import type { Scene as WasmScene } from './wasm/loader'
import { nodeRefFromJs, linkedSetKind } from './panels/treeModel'
import { getHideRestOfModel } from './settings/view'

/** `u64::MAX`: the Default swatch / no material. */
const NO_MATERIAL = BigInt('18446744073709551615')

/** What the Paint tool reports after a paint that landed on several copies. */
export interface LinkedPaint {
  /** Every copy, the painted one included. */
  copies: number
  /** The placement to paint instead for "Only this one"; null: offer Undo. */
  alone: { instance: bigint; material: bigint } | null
}

/** The definition whose copies share what an open component session edits. */
function sessionSet(scene: WasmScene): { def: bigint; others: bigint[] } | null {
  const def = scene.explode_session_component()
  if (def === undefined) return null
  // The entered copy is hidden for the session, so these are the others.
  const others = Array.from(scene.instances_of(def))
  return others.length > 0 ? { def, others } : null
}

/**
 * How many copies, the edited one included, a write to these solids
 * and placements shows on; 0 when it shows on one thing only.
 */
export function paintedCopies(scene: WasmScene, objects: readonly bigint[], instances: readonly bigint[]): number {
  if (scene.explode_session_component() !== undefined) {
    const session = sessionSet(scene)
    if (session === null) return 0
    const solids = new Set(scene.explode_session_objects() ?? [])
    const placed = new Set(
      (scene.session_members() ?? []).map(nodeRefFromJs).filter((n) => n.kind === 'instance').map((n) => n.id),
    )
    const inside = objects.some((o) => solids.has(o)) || instances.some((i) => placed.has(i))
    return inside ? session.others.length + 1 : 0
  }
  for (const object of objects) {
    const def = scene.owner_definition(0, object)
    if (def !== undefined && scene.definition_usage(def) > 1) return scene.definition_usage(def)
  }
  return 0
}

/**
 * Whether an object-scoped replace of `from`, clicked through `instance`, can
 * be redone as paint on that placement alone: the clicked copy was unpainted
 * and its set is a single solid.
 */
export function canPaintAlone(scene: WasmScene, object: bigint, instance: bigint | undefined, from: bigint): boolean {
  if (instance === undefined || from !== NO_MATERIAL) return false
  if (scene.explode_session_component() !== undefined || !scene.is_linked(instance)) return false
  const def = scene.instance_def(instance)
  return def !== undefined && scene.owner_definition(0, object) === def && linkedSetKind(scene, def) === 'object'
}

/**
 * How these solids and placements look: every triangle with its material, and
 * each placement's own. Two equal answers are a paint that changed nothing on
 * screen, however the kernel recorded it.
 */
export function paintLook(scene: WasmScene, objects: readonly bigint[], instances: readonly bigint[]): string {
  const parts = instances.map((i) => `i${i}:${scene.instance_material(i)}`)
  for (const object of objects) {
    const mesh = scene.object_mesh(object)
    try {
      const positions = mesh.positions()
      const indices = mesh.indices()
      const starts = mesh.group_starts()
      const counts = mesh.group_counts()
      const materials = mesh.group_material_ids()
      const backs = mesh.group_backs()
      const triangles: string[] = []
      for (let g = 0; g < starts.length; g++) {
        for (let at = starts[g]; at + 2 < starts[g] + counts[g]; at += 3) {
          const corners = [0, 1, 2].map((k) => pointKey(positions, indices[at + k])).sort()
          triangles.push(`${corners.join(';')}:${materials[g]}:${backs[g]}`)
        }
      }
      parts.push(`o${object}:${triangles.sort().join('|')}`)
    } finally {
      mesh.free()
    }
  }
  return parts.join('\n')
}

const pointKey = (p: Float32Array, i: number): string =>
  `${p[3 * i].toFixed(5)},${p[3 * i + 1].toFixed(5)},${p[3 * i + 2].toFixed(5)}`

/** The shared shape a person is editing, and how its other copies differ. */
export interface WatchedShape {
  def: bigint
  /** The other copies, and how many of them are scaled differently. */
  others: number
  scaled: number
  /** The session's members, or the definition's when no session is open. */
  objects: bigint[]
  /** Placements nested in the session, whose moves are shape edits too. */
  placements: bigint[]
}

/** The column lengths of a row-major 3×4 affine starting at `at`. */
const scales = (m: Float64Array, at = 0): number[] =>
  [0, 1, 2].map((c) => Math.hypot(m[at + c], m[at + 4 + c], m[at + 8 + c]))

const differs = (a: number[], b: number[]): boolean => a.some((v, i) => Math.abs(v - b[i]) > 1e-6)

/** The other copies of `entered` among `def`'s placements, when at least one
 *  of them is scaled differently. */
export function scaledSiblings(
  scene: WasmScene, def: bigint, entered: bigint,
): { others: number; scaled: number } | null {
  const pose = scene.instance_pose(entered)
  if (pose === undefined) return null
  const own = scales(pose)
  const others = Array.from(scene.instances_of(def)).filter((i) => i !== entered)
  const scaled = others.filter((i) => {
    const p = scene.instance_pose(i)
    return p !== undefined && differs(own, scales(p))
  }).length
  return scaled > 0 ? { others: others.length, scaled } : null
}

/** `outer` × `inner`, two row-major 3×4 affines: the linear part only. */
function composedScales(outer: ArrayLike<number>, inner: ArrayLike<number>): number[] {
  return [0, 1, 2].map((c) => Math.hypot(...[0, 1, 2].map((r) =>
    [0, 1, 2].reduce((sum, k) => sum + outer[4 * r + k] * inner[4 * k + c], 0))))
}

/**
 * The scale of every image of the open session's shape on another copy, the
 * copies Hide Rest hides included and the ones the person hid left out.
 * `session_sibling_frames` is what is drawn, so with Hide Rest on it lists
 * none; this builds the same frames from the placements' own poses.
 */
function siblingScales(scene: WasmScene, def: bigint): number[][] {
  if (!getHideRestOfModel()) {
    const frames = scene.session_sibling_frames()
    return Array.from({ length: frames.length / 12 }, (_v, i) => scales(frames, 12 * i))
  }
  // The inverse of the entered copy's pose.
  const entered = scene.component_sketch_frame(def)
  const solids = new Set(scene.explode_session_objects() ?? [])
  return Array.from(scene.session_placements()).flatMap((i) => {
    const pose = scene.instance_pose(i)
    if (pose === undefined || scene.node_effectively_hidden(2, i)) return []
    if (scene.instance_def(i) === def) return [composedScales(pose, entered)]
    // A copy of a component that nests this one: one image per distinct
    // place the shared solids land in it.
    const members = scene.instance_expanded_members(i)
    const poses = scene.instance_expanded_local_poses(i)
    const shown = scene.instance_expanded_shown(i)
    const locals = new Map<string, Float64Array>()
    members.forEach((object, at) => {
      if (shown[at] !== 1 || !solids.has(object)) return
      const local = poses.slice(12 * at, 12 * at + 12)
      locals.set(local.join(','), local)
    })
    return [...locals.values()].map((local) => composedScales(pose, local))
  })
}

/**
 * The shared shape under an open component session, or under `entered` (a copy
 * edited in place, with no session), when some other copy is scaled differently.
 */
export function watchedShape(scene: WasmScene, entered: bigint | null): WatchedShape | null {
  if (scene.explode_session_component?.() !== undefined) {
    const session = sessionSet(scene)
    if (session === null) return null
    // Each scale is of the map from the entered copy onto a sibling.
    const scaled = siblingScales(scene, session.def).filter((s) => differs([1, 1, 1], s)).length
    if (scaled === 0) return null
    return {
      def: session.def,
      others: session.others.length,
      scaled,
      objects: Array.from(scene.explode_session_objects() ?? []),
      placements: (scene.session_members() ?? []).map(nodeRefFromJs).filter((n) => n.kind === 'instance').map((n) => n.id),
    }
  }
  if (entered === null) return null
  const def = scene.instance_def(entered)
  if (def === undefined) return null
  const siblings = scaledSiblings(scene, def, entered)
  if (siblings === null) return null
  return { def, ...siblings, objects: Array.from(scene.component_member_objects(def)), placements: [] }
}

/** The geometry of a watched shape. Paint, names and tags leave it unchanged. */
export function shapeSignature(scene: WasmScene, shape: WatchedShape): string {
  const parts = shape.placements.map((i) => `i${i}:${scene.instance_pose(i)?.join(',')}`)
  for (const object of shape.objects) {
    const mesh = scene.object_mesh(object)
    try {
      const points = new Set<string>()
      const positions = mesh.positions()
      for (let i = 0; i < positions.length / 3; i++) points.add(pointKey(positions, i))
      const edges = mesh.edge_positions()
      const segments: string[] = []
      for (let i = 0; i + 1 < edges.length / 3; i += 2) {
        segments.push([pointKey(edges, i), pointKey(edges, i + 1)].sort().join('>'))
      }
      parts.push(`o${object}:${[...points].sort().join(';')}/${segments.sort().join(';')}`)
    } finally {
      mesh.free()
    }
  }
  return parts.join('\n')
}
