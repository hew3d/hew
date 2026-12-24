/**
 * Reproducing tests for Paint defects against the REAL compiled wasm kernel.
 */
import { readFile } from 'node:fs/promises'
import { resolve } from 'node:path'
import { fileURLToPath } from 'node:url'
import { beforeAll, describe, expect, it, vi } from 'vitest'
import init, { Scene } from '../wasm/pkg/wasm_api.js'
import type { Scene as WasmScene } from '../wasm/loader'
import { inheritedMaterialAt, MATERIAL_SENTINEL, PaintTool } from './PaintTool'
import type { Ray } from '../viewport/math'

const __dirname = fileURLToPath(new URL('.', import.meta.url))

beforeAll(async () => {
  await init({ module_or_path: await readFile(resolve(__dirname, '../wasm/pkg/wasm_api_bg.wasm')) })
})

/** A ray from straight above (x, 0.5). */
const down = (x: number): Ray => ({ origin: [x, 0.5, 10], direction: [0, 0, -1] })
const shift = (x: number) => new Float64Array([1, 0, 0, x, 0, 1, 0, 0, 0, 0, 1, 0])

function box(scene: Scene, x0: number, x1: number): bigint {
  const sketch = scene.begin_sketch_on_plane(0, 0, 0, 0, 0, 1)
  const c: Array<[number, number]> = [[x0, 0], [x1, 0], [x1, 1], [x0, 1]]
  for (let i = 0; i < 4; i++) {
    const a = c[i]
    const b = c[(i + 1) % 4]
    scene.sketch_add_segment(sketch, a[0], a[1], 0, b[0], b[1], 0)
  }
  return scene.extrude_region(sketch, scene.sketch_regions(sketch)[0], 1)
}

function setup() {
  const scene = new Scene()
  const red = scene.add_material('Red', 255, 0, 0, 255)
  const blue = scene.add_material('Blue', 0, 0, 255, 255)
  const green = scene.add_material('Green', 0, 255, 0, 255)
  const onToast = vi.fn()
  const tool = new PaintTool(scene as unknown as WasmScene, vi.fn(), onToast, vi.fn(), vi.fn())
  return { scene, tool, onToast, red, blue, green }
}

/** The face under `ray`, and the material it shows there. */
function shown(scene: Scene, ray: Ray): bigint {
  const pick = scene.pick_face(...ray.origin, ...ray.direction)!
  const info = scene.face_material(pick.object(), pick.face())!
  try {
    if (info.face() !== MATERIAL_SENTINEL) return info.face()
    if (info.object_default() !== MATERIAL_SENTINEL) return info.object_default()
    const instance = pick.instance()
    return instance === undefined
      ? MATERIAL_SENTINEL
      : inheritedMaterialAt(scene as unknown as WasmScene, instance, pick.object())
  } finally {
    info.free()
    pick.free()
  }
}

function paintFace(scene: Scene, ray: Ray, material: bigint): void {
  const pick = scene.pick_face(...ray.origin, ...ray.direction)!
  scene.paint_logical_face(pick.object(), pick.face(), material)
  pick.free()
}

/** A linked pair made from one box at x 0..1; the second copy at x 3..4. */
function linkedPair(scene: Scene): { a: bigint; b: bigint } {
  scene.duplicate_selection_array_linked(new Uint8Array([0]), new BigUint64Array([box(scene, 0, 1)]), shift(3), 1)
  const ids = [...scene.instance_ids()]
  const left = scene.pick_face(...down(0.5).origin, ...down(0.5).direction)!.instance()!
  return { a: left, b: ids.find((i) => i !== left)! }
}

describe('PaintTool audit (real kernel)', () => {
  // D1
  // D1 held: leaving the locked wearer behind or blocking before the click is undecided.
  it.fails('Shift-replace repaints the unlocked wearers when a locked solid wears the same material', () => {
    const { scene, tool, red, blue } = setup()
    const a = box(scene, 0, 1)
    const b = box(scene, 3, 4)
    scene.set_object_material(a, red)
    scene.set_object_material(b, red)
    scene.set_nodes_locked(new Uint8Array([0]), new BigUint64Array([b]), true)
    tool.setCurrentMaterial(blue)
    tool.setReplaceScope('document')
    tool.onPointerDown(null, down(0.5))
    expect(shown(scene, down(0.5))).toBe(blue)
    expect(shown(scene, down(3.5))).toBe(red)
  })

  // D2
  it('Ctrl+Shift-click replaces the color a face takes from its placement', () => {
    const { scene, tool, red, blue } = setup()
    scene.make_component(new Uint8Array([0]), new BigUint64Array([box(scene, 0, 1)]))
    scene.set_instance_material([...scene.instance_ids()][0], red)
    expect(shown(scene, down(0.5))).toBe(red)
    tool.setCurrentMaterial(blue)
    tool.setReplaceScope('object')
    tool.onPointerDown(null, down(0.5))
    expect(shown(scene, down(0.5))).toBe(blue)
  })

  // D3
  // D3 held: what "within the object" means for an unpainted linked copy is undecided.
  it.fails('Ctrl+Shift-click on an unpainted linked copy leaves the other copy its own color', () => {
    const { scene, tool, blue, green } = setup()
    const { b } = linkedPair(scene)
    scene.set_instance_material(b, green)
    expect(shown(scene, down(3.5))).toBe(green)
    tool.setCurrentMaterial(blue)
    tool.setReplaceScope('object')
    tool.onPointerDown(null, down(0.5))
    expect(shown(scene, down(0.5))).toBe(blue)
    expect(shown(scene, down(3.5))).toBe(green)
  })

  // D7
  // D7 held: sampling the face paint first changes a documented, tested eyedropper rule.
  it.fails('Alt-click through a painted placement samples the face its own paint', () => {
    const { scene, tool, red, blue } = setup()
    const solid = box(scene, 0, 1)
    paintFace(scene, down(0.5), red)
    scene.make_component(new Uint8Array([0]), new BigUint64Array([solid]))
    scene.set_instance_material([...scene.instance_ids()][0], blue)
    expect(shown(scene, down(0.5))).toBe(red)
    tool.setEyedropper(true)
    tool.onPointerDown(null, down(0.5))
    expect(tool.getCurrentMaterial()).toBe(red)
  })

  // D8
  // D8 held: the pick would have to carry the placement, a wasm-api change.
  it.fails('Alt-click on the second placement of a part inside a component samples its own color', () => {
    const { scene, tool, red, blue } = setup()
    scene.make_component(new Uint8Array([0]), new BigUint64Array([box(scene, 0, 1)]))
    const first = [...scene.instance_ids()][0]
    const second = scene.place_instance(scene.instance_def(first)!, shift(3))
    scene.set_instance_material(first, red)
    scene.set_instance_material(second, blue)
    scene.make_component(new Uint8Array([2, 2]), new BigUint64Array([first, second]))
    tool.setEyedropper(true)
    tool.onPointerDown(null, down(0.5))
    const sampled = [tool.getCurrentMaterial()]
    tool.onPointerDown(null, down(3.5))
    sampled.push(tool.getCurrentMaterial())
    expect(sampled).toEqual([red, blue])
  })

  // D16
  it('repainting a face its own color adds no undo step and keeps Redo', () => {
    const { scene, tool, red, blue } = setup()
    box(scene, 0, 1)
    box(scene, 3, 4)
    tool.setCurrentMaterial(red)
    tool.onPointerDown(null, down(0.5))
    tool.setCurrentMaterial(blue)
    tool.onPointerDown(null, down(3.5))
    scene.scene_undo().free()
    const depths = [scene.undo_depth(), scene.redo_depth()]
    tool.setCurrentMaterial(red)
    tool.onPointerDown(null, down(0.5))
    expect([scene.undo_depth(), scene.redo_depth()]).toEqual(depths)
  })

  // D16
  it('filling a solid with the material it already has adds no undo step', () => {
    const { scene, tool, red } = setup()
    scene.set_object_material(box(scene, 0, 1), red)
    const depth = scene.undo_depth()
    tool.setCurrentMaterial(red)
    tool.setWholeObject(true)
    tool.onPointerDown(null, down(0.5))
    expect(scene.undo_depth()).toBe(depth)
  })

  // D16
  it('painting a placement its own color adds no undo step', () => {
    const { scene, tool, red } = setup()
    scene.make_component(new Uint8Array([0]), new BigUint64Array([box(scene, 0, 1)]))
    scene.set_instance_material([...scene.instance_ids()][0], red)
    const depth = scene.undo_depth()
    tool.setCurrentMaterial(red)
    tool.onPointerDown(null, down(0.5))
    expect(scene.undo_depth()).toBe(depth)
  })

  // D26
  // D26 held: painting anyway or blocking on hover is undecided.
  it.fails('a plain click on a free linked copy is either blocked beforehand or paints it', () => {
    const { scene, tool, onToast, red, green } = setup()
    const { a, b } = linkedPair(scene)
    // Give the shared solid a base color (the Ctrl+Shift replace does).
    const pick = scene.pick_face(...down(0.5).origin, ...down(0.5).direction)!
    scene.replace_material(false, pick.object(), MATERIAL_SENTINEL, red)
    pick.free()
    const group = scene.group_nodes(new Uint8Array([2]), new BigUint64Array([b]))
    scene.set_nodes_locked(new Uint8Array([1]), new BigUint64Array([group]), true)
    tool.setCurrentMaterial(green)
    tool.onPointerMove(null, down(0.5))
    const hint = tool.hoverHint()
    onToast.mockClear()
    tool.onPointerDown(null, down(0.5))
    if (hint === null) expect(scene.instance_material(a)).toBe(green)
  })
})
