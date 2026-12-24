/**
 * Flip against the real compiled wasm kernel: Undo under a live tool, locks
 * and nested component faces.
 */

import { beforeAll, describe, expect, it, vi } from 'vitest'
import * as THREE from 'three'
import { FlipTool } from './FlipTool'
import { ScaleTool } from './ScaleTool'
import { ctxOfPlane } from './planeUnits'
import { initKernel, makeBox, type V3 } from './endOnScaleTape.kit'
import { gateCopyOperands } from '../lock/lockGate'
import { Scene } from '../wasm/pkg/wasm_api.js'
import type { Scene as WasmScene } from '../wasm/loader'
import type { NodeRef } from '../panels/treeModel'
import type { Ray } from '../viewport/math'
import type { Snap, Tool } from './types'

beforeAll(initKernel)

const obj = (id: bigint): NodeRef => ({ kind: 'object', id })
const shiftX = (x: number) => new Float64Array([1, 0, 0, x, 0, 1, 0, 0, 0, 0, 1, 0])
const redRay = (y: number, z: number): Ray => ({ origin: [50, y, z], direction: [-1, 0, 0] })
const ground: Snap = { x: 0, y: 0, z: 0, kind: 'ground' }
const bounds = (scene: Scene, id: bigint) => Array.from(scene.object_bounds(id, undefined))

function make(scene: Scene, selection: NodeRef[]) {
  const onToast = vi.fn()
  const tool = new FlipTool(scene as unknown as WasmScene, new THREE.Group(), null, selection, () => {}, onToast)
  tool.activate()
  return { tool, onToast }
}

describe('FlipTool audit', () => {
  // C20
  it('a flip after Undo mirrors about where the selection is now', () => {
    const scene = new Scene()
    const box = makeBox(scene, 0, 0, 1, 1, 0.5)
    scene.transform_selection(new Uint8Array([0]), new BigUint64Array([box]), new BigUint64Array(0), shiftX(1))
    const { tool } = make(scene, [obj(box)])
    scene.scene_undo().free()
    ;(tool as unknown as { onHistoryChanged?: () => void }).onHistoryChanged?.()
    expect(bounds(scene, box)[0]).toBeCloseTo(0, 9)
    const depth = scene.undo_depth()
    tool.onPointerDown(ground, redRay(0.5, 0.25))
    expect(scene.undo_depth()).toBe(depth + 1)
    // A box mirrored across its own middle stays put.
    expect(bounds(scene, box)[0]).toBeCloseTo(0, 6)
  })

  function lockedPair() {
    const scene = new Scene()
    const a = makeBox(scene, 0, 0, 1, 1, 0.5)
    const b = makeBox(scene, 3, 0, 4, 1, 0.5)
    scene.set_nodes_locked(new Uint8Array([0]), new BigUint64Array([b]), true)
    return { scene, a, b }
  }

  // C9
  it('the mirror plane is centered on what will flip, not on a locked item left behind', () => {
    const { scene, a, b } = lockedPair()
    const { tool } = make(scene, [obj(a), obj(b)])
    const depth = scene.undo_depth()
    tool.onPointerDown(ground, redRay(0.5, 0.25))
    expect(scene.undo_depth()).toBe(depth + 1)
    expect(bounds(scene, a)[0]).toBeCloseTo(0, 6)
  })

  // C1 held: the after-click toast is the accepted rule for selection commands, shared with Move and Rotate.
  it.fails('hovering a mirror plane over a locked selection says it is locked before the click', () => {
    const { scene, b } = lockedPair()
    const { tool } = make(scene, [obj(b)])
    tool.onPointerMove(ground, redRay(0.5, 0.25))
    expect(tool.hoveredPlane()).not.toBeNull()
    expect((tool as Tool).hoverHint?.() ?? '').toContain('Locked')
  })

  // C5
  it('a refused mirrored copy of something in a locked group offers the same Unlock as Move copy', () => {
    const scene = new Scene()
    const a = makeBox(scene, 0, 0, 1, 1, 0.5)
    const b = makeBox(scene, 3, 0, 4, 1, 0.5)
    const group = scene.group_nodes(new Uint8Array([0, 0]), new BigUint64Array([a, b]))
    scene.set_nodes_locked(new Uint8Array([1]), new BigUint64Array([group]), true)
    const moveToast = vi.fn()
    expect(gateCopyOperands(scene as unknown as WasmScene, [obj(a)], moveToast)).toBeNull()
    const { tool, onToast } = make(scene, [obj(a)])
    tool.toggleCopyMode()
    tool.onPointerDown(ground, redRay(0.5, 0.25))
    expect(onToast).toHaveBeenCalledTimes(1)
    expect(onToast.mock.calls[0][1]).toBe(moveToast.mock.calls[0][1])
  })

  // C13
  it('a face of a nested component part mirrors across the face under the cursor', () => {
    const scene = new Scene()
    const box = makeBox(scene, 0, 0, 1, 1, 1)
    scene.make_component(new Uint8Array([0]), new BigUint64Array([box]))
    const [inner] = [...scene.instance_ids()]
    scene.transform_selection(new Uint8Array([2]), new BigUint64Array([inner]), new BigUint64Array(0), shiftX(5))
    scene.make_component(new Uint8Array([2]), new BigUint64Array([inner]))
    const other = makeBox(scene, 0, 3, 1, 4, 1)
    const { tool } = make(scene, [obj(other)])
    // Straight at the nested part's far face, x = 6.
    const at: V3 = [20, 0.5, 0.9]
    const ray: Ray = { origin: at, direction: [-1, 0, 0] }
    tool.onPointerMove(null, ray)
    const plane = tool.hoveredPlane()
    expect(plane).toMatchObject({ kind: 'face' })
    expect((plane as { point: V3 }).point[0]).toBeCloseTo(6, 6)
  })

  it('a face of a part placed twice in a turned component uses the placement under the cursor', () => {
    const scene = new Scene()
    const box = makeBox(scene, 0, 0, 1, 1, 1)
    scene.make_component(new Uint8Array([0]), new BigUint64Array([box]))
    const [first] = [...scene.instance_ids()]
    const second = scene.duplicate_selection_array(new Uint8Array([2]), new BigUint64Array([first]), shiftX(5), 1, false)[0].id
    scene.make_component(new Uint8Array([2, 2]), new BigUint64Array([first, second]))
    const [outer] = [...scene.instance_ids()]
    // A quarter turn about blue, then 2 m along red: x becomes 2 - y, y is x.
    scene.transform_selection(
      new Uint8Array([2]), new BigUint64Array([outer]), new BigUint64Array(0),
      new Float64Array([0, -1, 0, 2, 1, 0, 0, 0, 0, 0, 1, 0]),
    )
    const other = makeBox(scene, 10, 0, 11, 1, 1)
    const { tool } = make(scene, [obj(other)])
    // Down the green axis onto the second part's far face, y = 6.
    tool.onPointerMove(null, { origin: [1.5, 20, 0.4], direction: [0, -1, 0] })
    const plane = tool.hoveredPlane() as { kind: string; point: V3; normal: V3 }
    expect(plane.kind).toBe('face')
    expect(plane.point[1]).toBeCloseTo(6, 6)
    expect(plane.normal[1]).toBeCloseTo(1, 6)
  })

  it('a mirrored copy takes a locked item too, so its plane is centered on everything selected', () => {
    const { scene, a, b } = lockedPair()
    const { tool } = make(scene, [obj(a), obj(b)])
    tool.onPointerMove(ground, redRay(0.5, 0.25))
    tool.toggleCopyMode() // a linked copy
    tool.toggleCopyMode() // an independent copy
    tool.onPointerDown(ground, redRay(0.5, 0.25))
    // Two boxes at 0..1 and 3..4, mirrored across x = 2, land on each other.
    const xs = [...scene.object_ids()].map((id) => Math.round(bounds(scene, id)[0]))
    expect(xs.sort()).toEqual([0, 0, 3, 3])
  })

  it('Undo of the selected drawing itself leaves the tool quiet', () => {
    const scene = new Scene()
    const d = scene.draft_begin_ctx(ctxOfPlane([0, 0, 0], [0, 0, 1]) as string, 'Line')
    scene.draft_add_segment(d, 0, 0, 0, 1, 1, 0).free()
    scene.draft_end(d)
    const [sketch] = [...scene.sketch_ids()]
    const { tool } = make(scene, [{ kind: 'sketch', id: sketch }])
    scene.scene_undo().free()
    expect(() => tool.onHistoryChanged()).not.toThrow()
    const scale = new ScaleTool(
      scene as unknown as WasmScene, new THREE.Group(), null, [{ kind: 'sketch', id: sketch }], () => {}, () => {},
    )
    expect(() => scale.onHistoryChanged()).not.toThrow()
  })
})
