/**
 * Where what a live gesture works on stands now. A Move, Rotate or Dimension
 * holds points picked on it, so when a write from outside the gesture (the
 * live API, an agent) changes the stamp, the points are stale and the gesture
 * ends. A write that leaves it alone, or one that is taken back, leaves the
 * stamp as it was and the gesture goes on.
 */

import type { NodeRef } from '../panels/treeModel'
import type { Scene as WasmScene } from '../wasm/loader'
import { isDraftRef, readPlaneUnits, type PlaneUnitsScene } from './planeUnits'

/** Two skewed maps: an Object's bounds under them change with any turn or
 *  mirror that its plain bounds hide, without tessellating it. */
const SKEWS: readonly number[][] = [
  [1, 0.37, 0.19, 0, 0.11, 1, 0.53, 0, 0.71, 0.23, 1, 0],
  [0.29, -1, 0.61, 0, 1, 0.43, -0.17, 0, -0.31, 0.67, 1, 0],
]

/** What can no longer be read stamps as gone. */
function read(value: () => unknown): string {
  try {
    const v = value()
    if (v === undefined || v === null) return '-'
    return typeof v === 'string' ? v : Array.from(v as ArrayLike<number | bigint>, String).join()
  } catch {
    return '?'
  }
}

function objectStamp(scene: WasmScene, id: bigint): string {
  return [read(() => scene.object_bounds(id)), ...SKEWS.map((m) => read(() => scene.object_bounds(id, new Float64Array(m))))].join('/')
}

export function sketchStamp(scene: WasmScene, sketch: bigint): string {
  try {
    return Array.from(scene.sketch_edge_list(sketch), (e) => read(() => scene.sketch_edge_endpoints(sketch, e))).join(';')
  } catch {
    return '?'
  }
}

/** A definition's members, hashed: a large model places the same definition
 *  many times, and its members are read once however many placements a stamp
 *  covers. */
export type DefStamps = Map<bigint, string>

function hash(text: string): string {
  let a = 0xdeadbeef
  let b = 0x41c6ce57
  for (let i = 0; i < text.length; i++) {
    const c = text.charCodeAt(i)
    a = Math.imul(a ^ c, 2654435761)
    b = Math.imul(b ^ c, 1597334677)
  }
  return `${(a >>> 0).toString(36)}.${(b >>> 0).toString(36)}.${text.length}`
}

function defStamp(scene: WasmScene, def: bigint, defs: DefStamps): string {
  let stamp = defs.get(def)
  if (stamp === undefined) {
    stamp = hash(Array.from(scene.component_member_objects(def), (id) => objectStamp(scene, id)).join('|'))
    defs.set(def, stamp)
  }
  return stamp
}

export function nodeStamp(scene: WasmScene, node: NodeRef, defs: DefStamps = new Map()): string {
  switch (node.kind) {
    case 'object':
      return objectStamp(scene, node.id)
    case 'group':
      try {
        return Array.from(scene.group_members(node.id), (m) => nodeStamp(scene, { kind: m.kind as NodeRef['kind'], id: m.id }, defs)).join('|')
      } catch {
        return '?'
      }
    case 'instance': {
      const pose = read(() => scene.instance_pose(node.id))
      try {
        const def = scene.instance_def(node.id)
        return def === undefined ? pose : `${pose}|${defStamp(scene, def, defs)}`
      } catch {
        return pose
      }
    }
    case 'sketch':
      return sketchStamp(scene, node.id)
    default:
      // A drawn shape: the whole drawing on its plane, since the lines joined
      // to it stretch with it.
      return isDraftRef(node) ? planeStamp(scene, node.ctx) : '?'
  }
}

/** Every line of the drawing on one plane. */
export function planeStamp(scene: WasmScene, ctx: string): string {
  try {
    const pu = readPlaneUnits(scene as unknown as PlaneUnitsScene, ctx)
    if (pu === null) return '-'
    return Array.from(pu.edgeByKey.values(), ({ edge }) => `${edge.a.join()},${edge.b.join()}`).sort().join(';')
  } catch {
    return '?'
  }
}

/** The stamp of a gesture's targets: nodes, guides, and the placement being
 *  edited, if any. */
export function targetStamp(
  scene: WasmScene,
  nodes: readonly NodeRef[],
  guides: readonly bigint[],
  activeInstance: bigint | null,
): string {
  const defs: DefStamps = new Map()
  return [
    activeInstance === null ? '' : read(() => scene.instance_pose(activeInstance)),
    ...nodes.map((n) => nodeStamp(scene, n, defs)),
    ...guides.map((g) => read(() => scene.guide_geometry(g))),
  ].join('#')
}
