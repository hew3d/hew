/**
 * Fillet on a solid inside a component inside a component, picked from
 * outside, through the real compiled wasm module.
 */

import { readFile } from 'node:fs/promises'
import { resolve } from 'node:path'
import { fileURLToPath } from 'node:url'
import * as THREE from 'three'
import { beforeAll, beforeEach, describe, expect, it, vi } from 'vitest'
import init, { Scene } from '../wasm/pkg/wasm_api.js'
import { FilletTool, type FilletHooks } from './FilletTool'
import { resetFilletSettingsForTest } from './filletSettings'
import { resolveHover } from './filletPick'
import type { Ray } from '../viewport/math'
import { setLengthUnit } from '../settings/units'

const __dirname = fileURLToPath(new URL('.', import.meta.url))

beforeAll(async () => {
  const wasmBytes = await readFile(resolve(__dirname, '../wasm/pkg/wasm_api_bg.wasm'))
  await init({ module_or_path: wasmBytes })
})

beforeEach(() => {
  resetFilletSettingsForTest()
  setLengthUnit('m')
})

/** A square [0,1]x[0,1] on the ground extruded 0.5. */
function makeBox(scene: Scene): bigint {
  const sketch = scene.begin_sketch_on_plane(0, 0, 0, 0, 0, 1)
  const c: Array<[number, number]> = [[0, 0], [1, 0], [1, 1], [0, 1]]
  for (let i = 0; i < 4; i++) {
    const a = c[i]
    const b = c[(i + 1) % 4]
    scene.sketch_add_segment(sketch, a[0], a[1], 0, b[0], b[1], 0)
  }
  return scene.extrude_region(sketch, scene.sketch_regions(sketch)[0], 0.5)
}

const wrap = (scene: Scene, kinds: number[], ids: bigint[]): bigint =>
  scene.make_component(new Uint8Array(kinds), new BigUint64Array(ids))

const shift = (x: number): Float64Array => new Float64Array([1, 0, 0, x, 0, 1, 0, 0, 0, 0, 1, 0])

const down = (x: number, y: number): Ray => ({ origin: [x, y, 10], direction: [0, 0, -1] })

function setup() {
  const scene = new Scene()
  const group = new THREE.Group()
  const hooks = {
    onCommit: vi.fn(),
    onSketchChange: vi.fn(),
    onToast: vi.fn(),
    onMeasurement: vi.fn(),
    requestRender: vi.fn(),
    setFaceMask: vi.fn(() => true),
    clearFaceMask: vi.fn(),
  }
  const tool = new FilletTool(scene, group, hooks as unknown as FilletHooks, { schedule: (cb) => cb() })
  return { scene, tool, hooks }
}

/** Hover the top edge at (x, y), arm, type `size` and press Enter. */
function filletAt(tool: FilletTool, x: number, y: number, size: string): void {
  tool.onPointerScreenMove(100, 100)
  tool.onPointerMove(null, down(x, y))
  tool.onPointerDown(null, down(x, y))
  tool.onPointerUp(null, down(x, y))
  for (const k of size) tool.onKey({ key: k } as KeyboardEvent)
  tool.onKey({ key: 'Enter' } as KeyboardEvent)
}

const sizes = (scene: Scene, object: bigint): number[] =>
  (JSON.parse(scene.blend_features_json(object)) as Array<{ size: number }>).map((f) => f.size)

describe('FilletTool on a nested component', () => {
  it('rounds a box two components deep', () => {
    const h = setup()
    const box = makeBox(h.scene)
    wrap(h.scene, [2], [wrap(h.scene, [0], [box])])
    filletAt(h.tool, 0.5, 0.004, '0.1')
    expect(h.hooks.onToast).not.toHaveBeenCalled()
    expect(sizes(h.scene, box)).toEqual([expect.closeTo(0.1, 6)])
    expect(h.hooks.onCommit).toHaveBeenCalledWith([box])
  })

  it('takes the typed size in world units through the second inner copy of a scaled placement', () => {
    const h = setup()
    const box = makeBox(h.scene)
    const first = wrap(h.scene, [0], [box])
    const second = h.scene.place_instance(h.scene.instance_def(first)!, shift(3))
    const outer = wrap(h.scene, [2, 2], [first, second])
    // A second outer copy, twice the size, off to the side.
    h.scene.place_instance(
      h.scene.instance_def(outer)!,
      new Float64Array([2, 0, 0, 20, 0, 2, 0, 0, 0, 0, 2, 0]),
    )
    // The second inner box of the big copy spans x 26..28.
    filletAt(h.tool, 27, 0.008, '0.2')
    expect(h.hooks.onToast).not.toHaveBeenCalled()
    expect(sizes(h.scene, box)).toEqual([expect.closeTo(0.1, 6)])
    // Every placement shows it: the small copy's edge is now a fillet face.
    const face = h.scene.pick_face(0.5, 0.004, 10, 0, 0, -1)!
    expect(h.scene.blend_of_face(face.object(), face.face())).not.toBeUndefined()
    face.free()
  })

  it('resizes and removes a fillet through a scaled placement', () => {
    const h = setup()
    const box = makeBox(h.scene)
    const outer = wrap(h.scene, [2], [wrap(h.scene, [0], [box])])
    h.scene.transform_instance(outer, new Float64Array([2, 0, 0, 0, 0, 2, 0, 0, 0, 0, 2, 0]))
    filletAt(h.tool, 1, 0.008, '0.2')
    expect(sizes(h.scene, box)).toEqual([expect.closeTo(0.1, 6)])
    // Away, then back onto the band: a click opens it, typing resizes.
    h.tool.cancel()
    filletAt(h.tool, 1, 0.05, '0.3')
    expect(h.hooks.onToast).not.toHaveBeenCalled()
    expect(sizes(h.scene, box)).toEqual([expect.closeTo(0.15, 6)])
    h.tool.cancel()
    h.tool.onPointerMove(null, down(1, 0.05))
    h.tool.onKey({ key: 'Delete' } as KeyboardEvent)
    expect(h.hooks.onToast).not.toHaveBeenCalled()
    expect(sizes(h.scene, box)).toEqual([])
  })

  it('picks one edge, not the face loop, on the second inner copy', () => {
    const h = setup()
    const box = makeBox(h.scene)
    const first = wrap(h.scene, [0], [box])
    const second = h.scene.place_instance(h.scene.instance_def(first)!, shift(3))
    wrap(h.scene, [2, 2], [first, second])
    const hover = resolveHover(h.scene, down(3.5, 0.004), { noPropagate: false, worldPerPixel: null })
    expect(hover.kind).toBe('edge')
    if (hover.kind === 'edge') expect(hover.chain.edges).toHaveLength(1)
  })

  it('refuses a locked outer component', () => {
    const h = setup()
    const box = makeBox(h.scene)
    const outer = wrap(h.scene, [2], [wrap(h.scene, [0], [box])])
    h.scene.set_nodes_locked(new Uint8Array([2]), new BigUint64Array([outer]), true)
    const steps = h.scene.undo_depth()
    filletAt(h.tool, 0.5, 0.004, '0.1')
    expect(h.scene.undo_depth()).toBe(steps)
    expect(h.hooks.onToast).toHaveBeenCalledWith(expect.stringMatching(/lock/i), expect.stringMatching(/^LockedNode/))
  })
})
