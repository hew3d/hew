/**
 * Move along a reference edge (`referenceEdge.ts`), driven through the REAL
 * compiled wasm module: the Viewport hands Move a `'parallel'` snap on the
 * line through the base point along the edge; Shift held there locks the
 * move to that line (`lockDirection`), and a typed distance runs along it.
 */

import { readFile } from 'node:fs/promises'
import { resolve } from 'node:path'
import { fileURLToPath } from 'node:url'
import * as THREE from 'three'
import { beforeAll, describe, expect, it, vi } from 'vitest'
import init, { Scene } from '../wasm/pkg/wasm_api.js'
import { MoveTool } from './MoveTool'
import { END_ON_REASON, VIEWS, key as press, makeBox, makeRig } from './endOnRed.kit'
import type { Snap } from './types'
import type { Scene as WasmScene } from '../wasm/loader'
import type { Ray } from '../viewport/math'
import type { NodeRef } from '../panels/treeModel'

const __dirname = fileURLToPath(new URL('.', import.meta.url))

beforeAll(async () => {
  const wasmBytes = await readFile(resolve(__dirname, '../wasm/pkg/wasm_api_bg.wasm'))
  await init({ module_or_path: wasmBytes })
})

function box(scene: Scene): bigint {
  const sketch = scene.begin_sketch_on_plane(0, 0, 0, 0, 0, 1)
  const pts: Array<[number, number]> = [[0, 0], [1, 0], [1, 1], [0, 1]]
  for (let i = 0; i < pts.length; i++) {
    const a = pts[i]
    const b = pts[(i + 1) % pts.length]
    scene.sketch_add_segment(sketch, a[0], a[1], 0, b[0], b[1], 0)
  }
  return scene.extrude_region(sketch, Array.from(scene.sketch_regions(sketch))[0], 1)
}

const down = (x: number, y: number): Ray => ({ origin: [x, y, 5], direction: [0, 0, -1] })
const key = (k: string): KeyboardEvent =>
  ({ key: k, repeat: false, preventDefault: () => { /* no-op */ } }) as unknown as KeyboardEvent

describe('Move along a reference edge', () => {
  it('Shift on the parallel line locks the move to it; a typed distance runs along it', () => {
    const scene = new Scene()
    const id = box(scene)
    const tool = new MoveTool(scene as unknown as WasmScene, new THREE.Group(), null, [], vi.fn(), vi.fn())
    tool.setSelection([{ kind: 'object', id } as NodeRef])
    expect(tool.referenceEdgeGesture()).toBeNull()

    const base: Snap = { x: 0, y: 0, z: 0, kind: 'endpoint', object: id, elementKind: 'vertex' }
    tool.onPointerDown(base, down(0, 0))
    expect(tool.referenceEdgeGesture()).toEqual({ anchor: [0, 0, 0] })

    const d = Math.SQRT1_2
    const parallel: Snap = { x: 2 * d, y: 2 * d, z: 0, kind: 'parallel', direction: [d, d, 0], from: [0, 0, 0] }
    tool.onPointerMove(parallel, down(2 * d, 2 * d))
    tool.setShiftHeld(true)
    expect(tool.snapConstraint()?.lockDirection).toEqual([d, d, 0])

    for (const k of ['3']) tool.onKey(key(k))
    tool.onKey(key('Enter'))
    const b = scene.object_bounds(id, undefined)
    expect(b[0]).toBeCloseTo(3 * d, 9)
    expect(b[1]).toBeCloseTo(3 * d, 9)
    expect(b[2]).toBeCloseTo(0, 9)
    // The gesture ended: no reference edge any more.
    expect(tool.referenceEdgeGesture()).toBeNull()
  })

  it('an arrow lock replaces the reference lock', () => {
    const scene = new Scene()
    const id = box(scene)
    const tool = new MoveTool(scene as unknown as WasmScene, new THREE.Group(), null, [], vi.fn(), vi.fn())
    tool.setSelection([{ kind: 'object', id } as NodeRef])
    tool.onPointerDown({ x: 0, y: 0, z: 0, kind: 'endpoint', object: id, elementKind: 'vertex' }, down(0, 0))
    const d = Math.SQRT1_2
    tool.onPointerMove({ x: d, y: d, z: 0, kind: 'parallel', direction: [d, d, 0], from: [0, 0, 0] }, down(d, d))
    tool.setShiftHeld(true)
    tool.onKey(key('ArrowUp'))
    const c = tool.snapConstraint()
    expect(c?.lockDirection).toBeUndefined()
    expect(c?.lockAxis).toBe(2)
  })
})

describe('Move and a reference edge under a lock', () => {
  it('under an arrow lock no parallel line is offered: the lock decides alone', () => {
    const scene = new Scene()
    const id = box(scene)
    const tool = new MoveTool(scene as unknown as WasmScene, new THREE.Group(), null, [], vi.fn(), vi.fn())
    tool.setSelection([{ kind: 'object', id } as NodeRef])
    tool.onPointerDown({ x: 0, y: 0, z: 0, kind: 'endpoint', object: id, elementKind: 'vertex' }, down(0, 0))
    tool.onKey(key('ArrowRight'))
    expect(tool.referenceEdgeGesture()).toEqual({})
    tool.onKey(key('ArrowDown'))
    expect(tool.referenceEdgeGesture()).toEqual({ anchor: [0, 0, 0] })
  })

  it('a reference lock seen end-on is shown blocked before the click, and the click waits', () => {
    const view = VIEWS[0] // Top view: a lock along blue points at the eye.
    const rig = makeRig(view.camera())
    const id = makeBox(rig.scene, 0, 0, 1, 1, 0.5)
    const commits = vi.fn()
    const tool = new MoveTool(rig.scene as never, rig.preview, null, [{ kind: 'object', id }], commits, (m: string) => rig.toasts.push(m))
    const at = (w: [number, number, number]) => rig.resolveAt(tool, w)
    const start = at([0.5, 0.5, 0.5])
    tool.onPointerDown(start.snap, start.ray)
    const base = tool.snapConstraint()!.anchor!
    tool.onPointerMove({ x: base[0], y: base[1], z: base[2] + 1, kind: 'parallel', direction: [0, 0, 1], from: base }, start.ray)
    tool.setShiftHeld(true)

    const away = at([2.5, 2, 0.5])
    tool.onPointerMove(away.snap, away.ray)
    expect(tool.blockedReason()).toBe(END_ON_REASON)
    tool.onPointerDown(away.snap, away.ray)
    expect(commits).not.toHaveBeenCalled()
    expect(rig.toasts).toEqual([])
    expect(tool.gestureInFlight()).toBe(true)

    // A typed length still runs along the lock.
    press(tool, '2')
    press(tool, 'Enter')
    expect(commits).toHaveBeenCalledTimes(1)
    expect(rig.scene.object_bounds(id, undefined)![2]).toBeCloseTo(2, 9)
    rig.free()
  })
})
