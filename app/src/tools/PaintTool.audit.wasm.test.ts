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
  it('Ctrl+Shift-click on an unpainted linked copy leaves the other copy its own color', () => {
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
  it('Alt-click through a painted placement samples the face its own paint', () => {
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
  it('Alt-click on the second placement of a part inside a component samples its own color', () => {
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

  it('Shift-click on the second placement of a part inside a component replaces its own color', () => {
    const { scene, tool, red, blue, green } = setup()
    scene.make_component(new Uint8Array([0]), new BigUint64Array([box(scene, 0, 1)]))
    const first = [...scene.instance_ids()][0]
    const second = scene.place_instance(scene.instance_def(first)!, shift(3))
    scene.set_instance_material(first, red)
    scene.set_instance_material(second, blue)
    scene.make_component(new Uint8Array([2, 2]), new BigUint64Array([first, second]))
    tool.setCurrentMaterial(green)
    tool.setReplaceScope('document')
    tool.onPointerDown(null, down(3.5))
    tool.setEyedropper(true)
    tool.onPointerDown(null, down(0.5))
    expect(tool.getCurrentMaterial()).toBe(red)
    tool.onPointerDown(null, down(3.5))
    expect(tool.getCurrentMaterial()).toBe(green)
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

  it('a drawing that is not a solid says so before the click and the click paints nothing', () => {
    const { scene, tool, onToast, blue } = setup()
    const sketch = scene.begin_sketch_on_plane(0, 0, 0, 0, 0, 1)
    const c: Array<[number, number]> = [[0, 0], [1, 0], [1, 1], [0, 1]]
    for (let i = 0; i < 4; i++) {
      const [a, b] = [c[i], c[(i + 1) % 4]]
      scene.sketch_add_segment(sketch, a[0], a[1], 0, b[0], b[1], 0)
    }
    tool.setCurrentMaterial(blue)
    // Inside the region, then on a line that closes nothing.
    scene.sketch_add_segment(sketch, 3, 0.5, 0, 4, 0.5, 0)
    for (const x of [0.5, 3.5]) {
      tool.onPointerMove(null, down(x))
      expect(tool.hoverHint()).toMatch(/drawing/i)
      tool.onPointerDown(null, down(x))
    }
    expect(onToast).not.toHaveBeenCalled()
    tool.onPointerMove(null, down(2))
    expect(tool.hoverHint()).toBeNull()
    tool.setEyedropper(true)
    tool.onPointerMove(null, down(0.5))
    expect(tool.hoverHint()).toBeNull()
    scene.free()
  })

  it('a drawing on a solid face, or behind a solid, leaves the solid paintable', () => {
    const { scene, tool, blue } = setup()
    const under = scene.begin_sketch_on_plane(0, 0, 0, 0, 0, 1)
    scene.sketch_add_segment(under, 0.2, 0.5, 0, 0.8, 0.5, 0)
    const obj = box(scene, 0, 1)
    const face = scene.pick_face(...down(0.5).origin, ...down(0.5).direction)!
    const d = scene.draft_begin_face(obj, face.face(), 'Line')
    face.free()
    scene.draft_add_segment(d, 0, 0.5, 1, 0.5, 0.5, 1).free()
    scene.draft_end(d)
    tool.setCurrentMaterial(blue)
    tool.onPointerMove(null, down(0.25))
    expect(tool.hoverHint()).toBeNull()
    tool.onPointerDown(null, down(0.25))
    expect(shown(scene, down(0.25))).toBe(blue)
    scene.free()
  })

  /** A perspective ray that meets the plane z=1 at (x, y). */
  const tilted = (x: number, y: number, z = 1): Ray => {
    const origin: [number, number, number] = [0.25, -2, 3]
    const d = [x - origin[0], y - origin[1], z - origin[2]]
    const n = Math.hypot(...d)
    return { origin, direction: [d[0] / n, d[1] / n, d[2] / n] }
  }

  /** A line at height `z` from x 0 to 0.5 along y = 0.5. */
  const drawLine = (scene: Scene, z: number): void => {
    const sketch = scene.begin_sketch_on_plane(0, 0, z, 0, 0, 1)
    scene.sketch_add_segment(sketch, 0, 0.5, z, 0.5, 0.5, z)
  }

  it('paints a tilted face just beside a line lying on it', () => {
    for (const y of [0.45, 0.501, 0.53, 0.56]) {
      const { scene, tool, blue } = setup()
      box(scene, 0, 1)
      drawLine(scene, 1)
      tool.setCurrentMaterial(blue)
      tool.onPointerMove(null, tilted(0.25, y))
      expect(tool.hoverHint(), `y ${y}`).toBeNull()
      tool.onPointerDown(null, tilted(0.25, y))
      expect(shown(scene, tilted(0.25, y)), `y ${y}`).toBe(blue)
      scene.free()
    }
  })

  it('a line floating over a tilted face is in front where the cursor is on it', () => {
    const { scene, tool, blue } = setup()
    box(scene, 0, 1)
    drawLine(scene, 1.1)
    tool.setCurrentMaterial(blue)
    const at = tilted(0.25, 0.5, 1.1)
    tool.onPointerMove(null, at)
    expect(tool.hoverHint()).toMatch(/drawing/i)
    tool.onPointerDown(null, at)
    expect(shown(scene, at)).not.toBe(blue)
    scene.free()
  })

  it('Alt-click over a drawing samples the face behind it', () => {
    const { scene, tool, red, blue } = setup()
    box(scene, 0, 1)
    paintFace(scene, tilted(0.25, 0.8), red)
    drawLine(scene, 1.1)
    tool.setCurrentMaterial(blue)
    tool.setEyedropper(true)
    const at = tilted(0.25, 0.5, 1.1)
    tool.onPointerMove(null, at)
    tool.onPointerDown(null, at)
    expect(tool.getCurrentMaterial()).toBe(red)
    scene.free()
  })
})
