/**
 * Scale: typed values, handles and the retype window, against a mock kernel.
 */

import { describe, expect, it, vi } from 'vitest'
import * as THREE from 'three'
import { ScaleTool } from './ScaleTool'
import type { NodeRef } from '../panels/treeModel'
import type { Ray } from '../viewport/math'
import type { Snap } from './types'

type V3 = [number, number, number]

function rayAt(target: V3): Ray {
  const off: V3 = [5.3, 7.1, 11.7]
  const len = Math.hypot(...off)
  return {
    origin: [target[0] + off[0], target[1] + off[1], target[2] + off[2]],
    direction: [-off[0] / len, -off[1] / len, -off[2] / len],
  }
}

const snapAt = (p: V3): Snap => ({ x: p[0], y: p[1], z: p[2], kind: 'ground' })

function boxMesh(id: bigint, min: V3, max: V3): THREE.Mesh {
  const mesh = new THREE.Mesh(new THREE.BoxGeometry(max[0] - min[0], max[1] - min[1], max[2] - min[2]))
  mesh.name = `Object_${id}`
  mesh.position.set((min[0] + max[0]) / 2, (min[1] + max[1]) / 2, (min[2] + max[2]) / 2)
  return mesh
}

/** A mock kernel whose history moves with every write, so the retype window
 *  behaves as in the app. */
function mockScene() {
  let gen = 1n
  const step = () => { gen += 1n; return { free: () => {} } }
  return {
    history_generation: vi.fn(() => gen),
    axes: vi.fn(() => new Float64Array([0, 0, 0, 1, 0, 0, 0, 1, 0, 0, 0, 1])),
    transform_selection: vi.fn((..._args: unknown[]) => { gen += 1n }),
    scene_undo: vi.fn(step),
    scene_redo: vi.fn(step),
    instance_pose: vi.fn(() => new Float64Array([1, 0, 0, 0, 0, 1, 0, 0, 0, 0, 1, 0])),
  }
}

function make(
  selection: NodeRef[],
  meshes: THREE.Object3D[],
  instanceGroup: ((id: bigint) => THREE.Group | null) | null = null,
  kernel: object = {},
) {
  const objectsGroup = new THREE.Group()
  if (meshes.length > 0) objectsGroup.add(...meshes)
  const preview = new THREE.Group()
  const scene = Object.assign(mockScene(), kernel)
  const onToast = vi.fn()
  const onMeasurement = vi.fn()
  const tool = new ScaleTool(scene as never, preview, objectsGroup, selection, () => {}, onToast, instanceGroup, onMeasurement)
  tool.activate()
  return { tool, scene, preview, onToast, onMeasurement }
}

function gizmoBox(preview: THREE.Group): THREE.Box3 {
  const gizmo = preview.getObjectByName('ScaleGizmo') as THREE.Group
  return (gizmo.children[0] as THREE.Box3Helper).box
}

const typeText = (tool: ScaleTool, text: string): void => {
  for (const ch of text) tool.onKey({ key: ch } as KeyboardEvent)
}
const enter = (tool: ScaleTool): void => tool.onKey({ key: 'Enter' } as KeyboardEvent)

function affine(scene: ReturnType<typeof mockScene>, call: number): number[] {
  return Array.from(scene.transform_selection.mock.calls[call][3] as Float64Array)
}

const A: NodeRef = { kind: 'object', id: 1n }
const B: NodeRef = { kind: 'object', id: 2n }

/** Grab the +X face grip of a box [0,1]^3. */
const grabRed = (tool: ScaleTool): void => tool.onPointerDown(snapAt([1, 0.5, 0.5]), rayAt([1, 0.5, 0.5]))

describe('ScaleTool audit: typed values', () => {
  // C10
  it('a typed length under 1% of the box is applied exactly', () => {
    const t = make([A], [boxMesh(1n, [0, 0, 0], [1, 1, 1])])
    grabRed(t.tool)
    typeText(t.tool, '0.5mm')
    enter(t.tool)
    expect(affine(t.scene, 0)[0]).toBeCloseTo(0.0005, 9)
  })
})

describe('ScaleTool audit: handles', () => {
  // C8
  it('a flat selection offers no handle that can only do nothing', () => {
    const t = make([A], [boxMesh(1n, [0, 0, 0], [2, 2, 0])])
    // The center of the flat box, seen from above: only the two zero-height
    // blue handles can be here.
    const ray: Ray = { origin: [1, 1, 10], direction: [0, 0, -1] }
    t.tool.onPointerDown(snapAt([1, 1, 0]), ray)
    expect(t.tool.capturingInput()).toBe(false)
  })

  // C12
  it('a typed size on a rotated component measures its geometry, not its rotated local box', () => {
    const group = new THREE.Group()
    group.matrixAutoUpdate = false
    group.matrix.makeRotationZ(Math.PI / 4)
    const geo = new THREE.CylinderGeometry(0.05, 0.05, 0.1, 64)
    geo.rotateX(Math.PI / 2)
    group.add(new THREE.Mesh(geo))
    group.updateMatrixWorld(true)
    // The kernel's answers for the same placement, so bounds taken from it
    // are as good as bounds taken from the rendered mesh.
    const pose = new Float64Array([Math.SQRT1_2, -Math.SQRT1_2, 0, 0, Math.SQRT1_2, Math.SQRT1_2, 0, 0, 0, 0, 1, 0])
    const kernel = {
      instance_pose: () => pose,
      instance_expanded_members: () => new BigUint64Array([7n]),
      instance_expanded_local_poses: () => new Float64Array([1, 0, 0, 0, 0, 1, 0, 0, 0, 0, 1, 0]),
      object_bounds: () => {
        const b = new THREE.Box3().setFromObject(group, true)
        return new Float64Array([...b.min.toArray(), ...b.max.toArray()])
      },
    }
    const t = make([{ kind: 'instance', id: 3n }], [], () => group, kernel)
    const box = gizmoBox(t.preview)
    const grip: V3 = [box.max.x, (box.min.y + box.max.y) / 2, (box.min.z + box.max.z) / 2]
    t.tool.onPointerDown(snapAt(grip), rayAt(grip))
    typeText(t.tool, '200mm')
    enter(t.tool)
    // The cylinder is 100 mm across, so 200 mm is twice.
    expect(affine(t.scene, 0)[0]).toBeCloseTo(2, 2)
  })
})

describe('ScaleTool audit: retype window', () => {
  function scaled() {
    const t = make([A], [boxMesh(1n, [0, 0, 0], [1, 1, 1]), boxMesh(2n, [3, 0, 0], [4, 1, 1])])
    grabRed(t.tool)
    typeText(t.tool, '2')
    enter(t.tool)
    expect(t.scene.transform_selection).toHaveBeenCalledTimes(1)
    return t
  }

  // C21 held: closing the window on a retype to 1 is documented, and ScaleTool.test.ts asserts it.
  it.fails('the window stays usable after a retype back to 1', () => {
    const t = scaled()
    typeText(t.tool, '1')
    enter(t.tool)
    expect(t.scene.scene_undo).toHaveBeenCalledTimes(1)
    expect(t.tool.capturesKey('3')).toBe(true)
  })

  // C24 held: Move and Rotate keep their windows across a selection change too, so it is one rule for all three.
  it.fails('a value typed after selecting something else does not rescale the previous object', () => {
    const t = scaled()
    t.tool.setSelection([B])
    typeText(t.tool, '3')
    enter(t.tool)
    const rescaledA = t.scene.transform_selection.mock.calls
      .slice(1)
      .some((c) => Array.from(c[1] as BigUint64Array).includes(1n))
    expect(rescaledA).toBe(false)
  })
})

describe('ScaleTool audit: locks', () => {
  it('locking a selected solid redraws the box without it', () => {
    let locked = false
    const t = make([A, B], [boxMesh(1n, [0, 0, 0], [1, 1, 1]), boxMesh(2n, [3, 0, 0], [4, 1, 1])], null, {
      node_locked: (_k: number, id: bigint) => locked && id === 2n,
      node_frozen: (_k: number, id: bigint) => (locked && id === 2n ? { kind: 'object', id } : undefined),
      node_parent: () => undefined,
    })
    expect(gizmoBox(t.preview).max.x).toBeCloseTo(4)
    locked = true
    t.tool.onDocumentChanged()
    expect(gizmoBox(t.preview).max.x).toBeCloseTo(1)
  })
})
