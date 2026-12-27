/**
 * Slice's blocked preview for a plane that would cut nothing, against the
 * REAL compiled wasm kernel.
 */
import { readFile } from 'node:fs/promises'
import { resolve } from 'node:path'
import { fileURLToPath } from 'node:url'
import { beforeAll, describe, expect, it, vi } from 'vitest'
import * as THREE from 'three'
import init, { Scene } from '../wasm/pkg/wasm_api.js'
import type { Scene as WasmScene } from '../wasm/loader'
import { SliceTool } from './SliceTool'
import { cueColors } from './FollowMeTool'
import type { BlockedEntry, Snap } from './types'
import type { Ray } from '../viewport/math'

const __dirname = fileURLToPath(new URL('.', import.meta.url))

beforeAll(async () => {
  await init({ module_or_path: await readFile(resolve(__dirname, '../wasm/pkg/wasm_api_bg.wasm')) })
})

const HINT = 'This cut would miss the solid. Type a distance; a minus sign goes the other way.'
const DOWN: Ray = { origin: [0.5, 0.5, 10], direction: [0, 0, -1] }

/** A 1 m cube on the ground. */
function box(scene: Scene): bigint {
  const sketch = scene.begin_sketch_on_plane(0, 0, 0, 0, 0, 1)
  const c: Array<[number, number]> = [[0, 0], [1, 0], [1, 1], [0, 1]]
  for (let i = 0; i < 4; i++) {
    const [a, b] = [c[i], c[(i + 1) % 4]]
    scene.sketch_add_segment(sketch, a[0], a[1], 0, b[0], b[1], 0)
  }
  return scene.extrude_region(sketch, scene.sketch_regions(sketch)[0], 1)
}

/** The snap of a hover on the box's top face. */
function topSnap(scene: Scene, object: bigint, instance?: bigint): Snap {
  const pick = scene.pick_face(0.5, 0.5, 10, 0, 0, -1)!
  const element = pick.face()
  pick.free()
  return { x: 0.5, y: 0.5, z: 1, kind: 'on-face', elementKind: 'face', object, element, instance }
}

function setup(scene: Scene) {
  const preview = new THREE.Group()
  const committed = vi.fn()
  const toast = vi.fn()
  const readout: Array<[string, BlockedEntry | undefined]> = []
  const tool = new SliceTool(
    scene as unknown as WasmScene, preview, committed, toast,
    (text, opts) => { readout.push([text, opts?.blocked]) },
  )
  const color = () => {
    const group = preview.children[0] as THREE.Group
    return ((group.children[0] as THREE.Mesh).material as THREE.MeshBasicMaterial).color.getHex()
  }
  const key = (k: string) => tool.onKey({ key: k, preventDefault() {} } as KeyboardEvent)
  const isRed = () => color() === cueColors().blocked
  return { tool, committed, toast, readout, key, isRed }
}

describe('SliceTool — a plane that would cut nothing', () => {
  it('is red on a box face, and a click does nothing and says nothing', () => {
    const scene = new Scene()
    const object = box(scene)
    const { tool, committed, toast, isRed } = setup(scene)
    const snap = topSnap(scene, object)
    tool.onPointerMove(snap, DOWN)
    expect(isRed()).toBe(true)
    expect(tool.hoverHint()).toBe(HINT)
    expect(tool.statusHint()).toBe(HINT)
    const slice = vi.spyOn(scene, 'slice_object')
    tool.onPointerDown(snap, DOWN)
    expect(slice).not.toHaveBeenCalled()
    expect(committed).not.toHaveBeenCalled()
    expect(toast).not.toHaveBeenCalled()
    expect(isRed()).toBe(true)
    scene.free()
  })

  it('leaves red as soon as a typed distance cuts, and a click then cuts', () => {
    const scene = new Scene()
    const object = box(scene)
    const { tool, committed, toast, readout, key, isRed } = setup(scene)
    const snap = topSnap(scene, object)
    tool.onPointerMove(snap, DOWN)

    // Outward from the face: still nothing to cut, and the box says why.
    key('1')
    expect(isRed()).toBe(true)
    expect(readout.at(-1)![1]).toEqual({ code: 'PlaneMissesSolid', reason: HINT })
    key('Enter')
    expect(toast).not.toHaveBeenCalled()
    expect(committed).not.toHaveBeenCalled()
    expect(tool.capturingInput()).toBe(true)

    // The next digit replaces the value that did nothing.
    key('2')
    expect(readout.at(-1)![0]).not.toContain('12')

    key('Escape')
    for (const k of '-0.5') key(k)
    expect(isRed()).toBe(false)
    expect(readout.at(-1)![1]).toBeUndefined()
    expect(tool.hoverHint()).toBeNull()
    expect(tool.statusHint()).not.toBe(HINT)
    tool.onPointerDown(snap, DOWN)
    expect(toast).not.toHaveBeenCalled()
    expect(committed).toHaveBeenCalledTimes(1)
    scene.free()
  })

  it('judges a linked copy in world space', () => {
    const scene = new Scene()
    scene.duplicate_selection_array(
      new Uint8Array([0]), new BigUint64Array([box(scene)]),
      new Float64Array([1, 0, 0, 5, 0, 1, 0, 0, 0, 0, 1, 0]), 1, true,
    )
    const pick = scene.pick_face(0.5, 0.5, 10, 0, 0, -1)!
    const object = pick.object()
    const first = pick.instance()!
    pick.free()
    expect(scene.is_linked(first)).toBe(true)
    const { tool, committed, toast, key, isRed } = setup(scene)
    tool.onPointerMove(topSnap(scene, object, first), DOWN)
    // The snap is instanced geometry: the plane follows the blue axis.
    expect(isRed()).toBe(true)
    for (const k of '-0.5') key(k)
    expect(isRed()).toBe(false)
    key('Enter')
    expect(toast).not.toHaveBeenCalled()
    expect(committed).toHaveBeenCalledTimes(1)
    scene.free()
  })

  it('judges again when the document changes under a still pointer', () => {
    const scene = new Scene()
    const object = box(scene)
    const { tool, isRed } = setup(scene)
    tool.onPointerMove({ x: 0.5, y: 0.5, z: 0.5, kind: 'on-face' }, DOWN)
    expect(isRed()).toBe(false)
    scene.transform_object(object, new Float64Array([1, 0, 0, 0, 0, 1, 0, 0, 0, 0, 1, 2]))
    tool.onDocumentChanged()
    expect(isRed()).toBe(true)
    scene.free()
  })

  for (const [name, gone] of [
    ['an Undo', (scene: Scene) => scene.scene_undo().free()],
    ['an outside delete', (scene: Scene, object: bigint) => scene.delete_node(0, object)],
  ] as const) {
    it(`Enter after ${name} does not cut the solid that went`, () => {
      const scene = new Scene()
      const object = box(scene)
      const { tool, toast, key } = setup(scene)
      tool.onPointerMove(topSnap(scene, object), DOWN)
      for (const k of '-0.5') key(k)
      gone(scene, object)
      tool.onDocumentChanged()
      const slice = vi.spyOn(scene, 'slice_object')
      key('Enter')
      expect(slice).not.toHaveBeenCalled()
      expect(toast.mock.calls).toEqual([['Hover a solid\'s face before slicing']])
      scene.free()
    })
  }

  it('drops the red state and hint over empty sky', () => {
    const scene = new Scene()
    const object = box(scene)
    const { tool, isRed, readout, key } = setup(scene)
    tool.onPointerMove(topSnap(scene, object), DOWN)
    key('1')
    expect(isRed()).toBe(true)
    tool.onPointerMove(null, { origin: [0.5, 0.5, 10], direction: [0, 0, 1] })
    expect(isRed()).toBe(false)
    expect(tool.hoverHint()).toBeNull()
    expect(tool.statusHint()).not.toBe(HINT)
    expect(readout.at(-1)![1]).toBeUndefined()
    scene.free()
  })
})
