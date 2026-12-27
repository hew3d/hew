/**
 * Push/Pull against the real kernel inside a component instance scaled
 * unevenly (2x in X): the face moves the distance asked for in the world,
 * the preview's verdict is asked about that same push, and the ghost of a
 * new solid is the solid the click makes.
 */

import { readFile } from 'node:fs/promises'
import { resolve } from 'node:path'
import { fileURLToPath } from 'node:url'
import * as THREE from 'three'
import { beforeAll, describe, expect, it, vi } from 'vitest'
import init, { Scene } from '../wasm/pkg/wasm_api.js'
import { PushPullTool } from './PushPullTool'
import type { Scene as WasmScene } from '../wasm/loader'
import type { Ray } from '../viewport/math'
import { makeBox, on } from './staleGesture.kit'

beforeAll(async () => {
  const here = fileURLToPath(new URL('.', import.meta.url))
  await init({ module_or_path: await readFile(resolve(here, '../wasm/pkg/wasm_api_bg.wasm')) })
})

/** A ray from above down onto the point (x, y). */
const above = (x: number, y: number): Ray => ({ origin: [x, y, 9], direction: [0, 0, -1] })
/** A ray from the +X side at height `z`. */
const side = (z: number): Ray => ({ origin: [9, 0.5, z], direction: [-1, 0, 0] })

/** A unit box as a component, its instance 2 wide in X and `tall` in Z,
 *  entered for editing. */
function entered(tall = 1) {
  const scene = new Scene()
  const instance = scene.make_component(new Uint8Array([0]), new BigUint64Array([makeBox(scene, 1)]))
  scene.transform_instance(instance, new Float64Array([2, 0, 0, 0, 0, 1, 0, 0, 0, 0, tall, 0]))
  const component = scene.instance_def(instance)!
  const member = scene.component_member_objects(component)[0]
  const onToast = vi.fn()
  const tool = new PushPullTool(scene as unknown as WasmScene, new THREE.Group(), vi.fn(), onToast, vi.fn())
  tool.setEditContext({ kind: 'instance', id: instance, component })
  const pose = () => scene.instance_pose(instance)!
  const bounds = () => scene.object_bounds(member, pose())
  const type = (...keys: string[]) => { for (const k of keys) tool.onKey({ key: k } as KeyboardEvent) }
  /** Click the top face, a drag then runs along +Z. */
  const grabTop = () => {
    tool.onPointerMove(on(1, 0.5, tall), above(1, 0.5))
    tool.onPointerDown(on(1, 0.5, tall), above(1, 0.5))
  }
  /** Click the +X face, a drag then runs along +X. */
  const grabSide = () => {
    tool.onPointerMove(on(2, 0.5, 0.5), side(0.5))
    tool.onPointerDown(on(2, 0.5, 0.5), side(0.5))
  }
  const at = (x: number, z: number) => on(x, 0.5, z, 'endpoint')
  const move = (x: number, z: number) => tool.onPointerMove(at(x, z), above(x, 0.5))
  const down = (x: number, z: number) => tool.onPointerDown(at(x, z), above(x, 0.5))
  return { scene, tool, onToast, instance, member, bounds, type, grabTop, grabSide, move, down }
}

describe('Push/Pull inside an unevenly scaled instance', () => {
  it('a drag snapped to a point moves the face to it', () => {
    const t = entered()
    t.grabSide()
    t.move(2.5, 1)
    t.down(2.5, 1)
    expect(t.onToast).not.toHaveBeenCalled()
    expect(t.bounds()[3]).toBeCloseTo(2.5, 9)
  })

  it('a typed distance is that far in the world, and a retype replaces it', () => {
    const t = entered()
    t.grabSide()
    t.type('5', '0', '0', 'm', 'm', 'Enter')
    expect(t.onToast).not.toHaveBeenCalled()
    expect(t.bounds()[3]).toBeCloseTo(2.5, 9)
    t.type('2', '5', '0', 'm', 'm', 'Enter')
    expect(t.bounds()[3]).toBeCloseTo(2.25, 9)
  })

  it('an unstretched axis moves by the typed distance too', () => {
    const t = entered()
    t.grabTop()
    t.type('5', '0', '0', 'm', 'm', 'Enter')
    expect(t.bounds()[5]).toBeCloseTo(1.5, 9)
  })

  it('a double-click repeats the last depth', () => {
    const t = entered()
    t.grabTop()
    t.move(1, 1.5)
    t.down(1, 1.5)
    t.tool.onPointerMove(on(1, 0.5, 1.5), above(1, 0.5))
    t.tool.onPointerDown(on(1, 0.5, 1.5), above(1, 0.5))
    t.tool.onDoubleClick(null, above(1, 0.5))
    expect(t.bounds()[5]).toBeCloseTo(2, 9)
  })

  it('judges the preview by the same push the click makes', () => {
    // 3 tall in the world over a box 1 high: 2 is short of the far side,
    // 3 would remove the object.
    const t = entered(3)
    t.grabTop()
    t.move(1, 1)
    expect(t.tool.hoverHint()).toBeNull()
    t.move(1, 0)
    expect(t.tool.hoverHint()).toContain('remove the whole object')
    t.down(1, 0)
    expect(t.bounds()[5]).toBeCloseTo(3, 9)
  })

  it('a push half as deep on an unscaled axis is blocked only at the far side', () => {
    const t = entered()
    t.grabTop()
    t.move(1, 0)
    expect(t.tool.hoverHint()).toContain('remove the whole object')
    t.down(1, 0)
    expect(t.bounds()[5]).toBeCloseTo(1, 9)
    expect(t.onToast).not.toHaveBeenCalled()
  })
})

/** Tilted 30 degrees about Y, then 2x tall: a flat face's sweep would lean. */
const TILTED = (() => {
  const [c, s] = [Math.cos(Math.PI / 6), Math.sin(Math.PI / 6)]
  return new Float64Array([c, 0, s, 0, 0, 1, 0, 0, -2 * s, 0, 2 * c, 0])
})()

/** The distinct corners of what `group` draws, or of `object` at `pose`. */
const corners = (points: number[][]) =>
  [...new Set(points.map((p) => p.map((v) => (Math.round(v * 1e4) / 1e4 + 0).toFixed(4)).join(' ')))].sort()
function ghostCorners(group: THREE.Group): string[] {
  const points: number[][] = []
  group.traverse((o) => {
    if (!(o instanceof THREE.Mesh)) return
    const at = o.geometry.getAttribute('position')
    for (let i = 0; i < at.count; i++) points.push([at.getX(i), at.getY(i), at.getZ(i)])
  })
  return corners(points)
}
function solidCorners(scene: Scene, object: bigint, pose?: Float64Array): string[] {
  const m = pose ?? new Float64Array([1, 0, 0, 0, 0, 1, 0, 0, 0, 0, 1, 0])
  const points: number[][] = []
  const at = scene.object_mesh(object).positions()
  for (let i = 0; i < at.length; i += 3) {
    points.push([0, 4, 8].map((r) => m[r] * at[i] + m[r + 1] * at[i + 1] + m[r + 2] * at[i + 2] + m[r + 3]))
  }
  return corners(points)
}

describe('the ghost of a new solid through an unevenly scaled instance', () => {
  it('a new object from a face is the ghost it was pulled as', () => {
    const scene = new Scene()
    const instance = scene.wrap_linked(0, makeBox(scene, 1))
    scene.transform_instance(instance, TILTED)
    const group = new THREE.Group()
    const [made, toast] = [vi.fn(), vi.fn()]
    const tool = new PushPullTool(scene as unknown as WasmScene, group, made, toast, vi.fn())
    // The app lets a linked copy's face be pushed at the top level.
    tool.setFaceEligibility(() => true)
    tool.toggleExtrudeAsNew()
    const hit = scene.pick_face(0.8, 0.5, 9, 0, 0, -1)!
    const z = 9 - hit.depth()
    tool.onPointerMove(on(0.8, 0.5, z), above(0.8, 0.5))
    tool.onPointerDown(on(0.8, 0.5, z), above(0.8, 0.5))
    for (const k of ['5', '0', '0', 'm', 'm']) tool.onKey({ key: k } as KeyboardEvent)
    const ghost = ghostCorners(group)
    tool.onKey({ key: 'Enter' } as KeyboardEvent)
    expect(toast).not.toHaveBeenCalled()
    expect(ghost).toHaveLength(8)
    expect(solidCorners(scene, made.mock.calls[0][0])).toEqual(ghost)
  })

  it('a region drawn inside is the ghost it was pulled as', () => {
    const scene = new Scene()
    const instance = scene.make_component(new Uint8Array([0]), new BigUint64Array([makeBox(scene, 1)]))
    scene.transform_instance(instance, TILTED)
    const sketch = scene.begin_sketch_on_plane_in_instance(instance, 0, 0, 5, 0, 0, 1)
    const inverse = new THREE.Matrix4().set(
      ...([...TILTED, 0, 0, 0, 1] as Parameters<THREE.Matrix4['set']>),
    ).invert()
    const local = [[4, 0], [5, 0], [5, 1], [4, 1]].map(([x, y]) => new THREE.Vector3(x, y, 5).applyMatrix4(inverse))
    local.forEach((a, i) => {
      const b = local[(i + 1) % 4]
      scene.sketch_add_segment(sketch, a.x, a.y, a.z, b.x, b.y, b.z)
    })
    const group = new THREE.Group()
    const [made, toast] = [vi.fn(), vi.fn()]
    const tool = new PushPullTool(scene as unknown as WasmScene, group, made, toast, vi.fn())
    tool.setEditContext({ kind: 'instance', id: instance, component: scene.instance_def(instance)! })
    tool.onPointerMove(on(4.5, 0.5, 5), above(4.5, 0.5))
    tool.onPointerDown(on(4.5, 0.5, 5), above(4.5, 0.5))
    // Snapped 0.5 above the drawing.
    tool.onPointerMove(on(4.5, 0.5, 5.5, 'endpoint'), above(4.5, 0.5))
    const ghost = ghostCorners(group)
    tool.onPointerDown(on(4.5, 0.5, 5.5, 'endpoint'), above(4.5, 0.5))
    expect(toast).not.toHaveBeenCalled()
    expect(ghost).toHaveLength(8)
    expect(solidCorners(scene, made.mock.calls[0][0], TILTED)).toEqual(ghost)
    expect(Math.max(...ghost.map((c) => Number(c.split(' ')[2])))).toBeCloseTo(5.5, 4)
  })
})
