/**
 * Slice on a component that is not a linked copy, against the REAL compiled
 * wasm kernel: it cuts like a linked copy, and where it cannot the plane is
 * in the blocked color, with the reason, before the click.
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
import type { EditContext, Snap } from './types'
import type { Ray } from '../viewport/math'

const __dirname = fileURLToPath(new URL('.', import.meta.url))

beforeAll(async () => {
  await init({ module_or_path: await readFile(resolve(__dirname, '../wasm/pkg/wasm_api_bg.wasm')) })
})

const ray = (x: number, y = 0.5): Ray => ({ origin: [x, y, 10], direction: [0, 0, -1] })
const identityAt = (x: number) => new Float64Array([1, 0, 0, x, 0, 1, 0, 0, 0, 0, 1, 0])

function box(scene: Scene, x = 0): bigint {
  const sketch = scene.begin_sketch_on_plane(0, 0, 0, 0, 0, 1)
  const c: Array<[number, number]> = [[x, 0], [x + 1, 0], [x + 1, 1], [x, 1]]
  for (let i = 0; i < 4; i++) {
    const [a, b] = [c[i], c[(i + 1) % 4]]
    scene.sketch_add_segment(sketch, a[0], a[1], 0, b[0], b[1], 0)
  }
  return scene.extrude_region(sketch, scene.sketch_regions(sketch)[0], 1)
}

const component = (scene: Scene, object: bigint): bigint =>
  scene.make_component(new Uint8Array([0]), new BigUint64Array([object]))

function snapAt(scene: Scene, x: number, y = 0.5): Snap {
  const pick = scene.pick_face(x, y, 10, 0, 0, -1)!
  const [object, element, instance] = [pick.object(), pick.face(), pick.instance()]
  pick.free()
  return { x, y, z: 1, kind: 'on-face', elementKind: 'face', object, element, instance }
}

function setup(scene: Scene, ctx: EditContext = { kind: 'top' }) {
  const preview = new THREE.Group()
  const committed = vi.fn()
  const toast = vi.fn()
  const tool = new SliceTool(scene as unknown as WasmScene, preview, committed, toast)
  tool.setEditContext(ctx)
  const color = () => {
    const group = preview.children[0] as THREE.Group
    return ((group.children[0] as THREE.Mesh).material as THREE.MeshBasicMaterial).color.getHex()
  }
  const key = (k: string) => tool.onKey({ key: k, preventDefault() {} } as KeyboardEvent)
  const isRed = () => color() === cueColors().blocked
  const hover = (x: number, y = 0.5) => tool.onPointerMove(snapAt(scene, x, y), ray(x, y))
  const click = (x: number, y = 0.5) => tool.onPointerDown(snapAt(scene, x, y), ray(x, y))
  const planeNormal = () => {
    // The quad's own triangle, in the group's frame.
    const geo = ((preview.children[0] as THREE.Group).children[0] as THREE.Mesh).geometry
    const p = geo.getAttribute('position')
    const v = (i: number) => new THREE.Vector3(p.getX(i), p.getY(i), p.getZ(i))
    return v(1).sub(v(0)).cross(v(2).sub(v(0))).normalize()
  }
  /** Cut 0.5 m below the hovered top face. */
  const cutDown = (x: number, y = 0.5) => {
    hover(x, y)
    for (const k of '-0.5') key(k)
    key('Enter')
  }
  return { tool, committed, toast, hover, click, key, isRed, cutDown, planeNormal }
}

/** Sorted world `[lo…, hi…]` boxes of the live parts of `instance`. */
function partBoxes(scene: Scene, instance: bigint): number[][] {
  const pose = scene.instance_pose(instance)!
  return Array.from(scene.instance_expanded_members(instance), (o) =>
    Array.from(scene.object_bounds(o, pose), (v) => Math.round(v * 1000) / 1000),
  ).sort((a, b) => a.join().localeCompare(b.join()))
}

/** A blocked hover: red, the reason on screen, and a click that changes
 *  nothing and repeats the reason. */
function expectBlocked(s: ReturnType<typeof setup>, x: number, reason: string, y = 0.5) {
  s.hover(x, y)
  expect(s.isRed()).toBe(true)
  expect(s.tool.hoverHint()).toContain(reason)
  expect(s.tool.statusHint()).toContain(reason)
  s.click(x, y)
  expect(s.committed).not.toHaveBeenCalled()
  expect(s.toast.mock.calls.map((c) => c[0])).toEqual([s.tool.hoverHint()])
}

describe('SliceTool — a component with one copy', () => {
  it('is not red, and cuts', () => {
    const scene = new Scene()
    const instance = component(scene, box(scene))
    const s = setup(scene)
    s.cutDown(0.5)
    expect(s.toast).not.toHaveBeenCalled()
    expect(s.committed).toHaveBeenCalledWith(expect.anything(), instance)
    expect(partBoxes(scene, instance)).toEqual([[0, 0, 0, 1, 1, 0.5], [0, 0, 0.5, 1, 1, 1]])
    scene.free()
  })

  it('cuts where the preview showed it on a turned, unevenly scaled instance', () => {
    const scene = new Scene()
    const instance = component(scene, box(scene))
    // Scale 2 along x, then a quarter turn about z, then move to x = 3.
    scene.transform_instance(instance, new Float64Array([0, -1, 0, 3, 2, 0, 0, 0, 0, 0, 1, 0]))
    const s = setup(scene)
    s.cutDown(2.5, 1)
    expect(s.toast).not.toHaveBeenCalled()
    expect(partBoxes(scene, instance)).toEqual([[2, 0, 0, 3, 2, 0.5], [2, 0, 0.5, 3, 2, 1]])
    scene.free()
  })

  it('lays the plane flat on a face of a turned instance', () => {
    const scene = new Scene()
    const instance = component(scene, box(scene))
    // A quarter turn about x: the definition's -y face now faces up.
    scene.transform_instance(instance, new Float64Array([1, 0, 0, 0, 0, 0, -1, 1, 0, 1, 0, 0]))
    const s = setup(scene)
    s.hover(0.5)
    expect(Math.abs(s.planeNormal().z)).toBeCloseTo(1, 9)
    scene.free()
  })

  it('cuts only the hovered part of a component with several', () => {
    const scene = new Scene()
    const instance = scene.make_component(new Uint8Array([0, 0]), new BigUint64Array([box(scene), box(scene, 3)]))
    const s = setup(scene)
    s.cutDown(3.5)
    expect(s.toast).not.toHaveBeenCalled()
    expect(partBoxes(scene, instance)).toEqual([[0, 0, 0, 1, 1, 1], [3, 0, 0, 4, 1, 0.5], [3, 0, 0.5, 4, 1, 1]])
    scene.free()
  })

  it('cuts inside an open group, and a component editing session cuts its plain parts', () => {
    for (const open of ['group', 'component'] as const) {
      const scene = new Scene()
      const instance = component(scene, box(scene))
      if (open === 'group') {
        scene.open_group_session(scene.group_nodes(new Uint8Array([2, 0]), new BigUint64Array([instance, box(scene, 3)])))
      } else {
        scene.open_explode_session(instance)
      }
      const s = setup(scene)
      s.cutDown(0.5)
      expect(s.toast).not.toHaveBeenCalled()
      expect(s.committed).toHaveBeenCalledTimes(1)
      scene.free()
    }
  })

  it('is red when the component is locked', () => {
    const scene = new Scene()
    const instance = component(scene, box(scene))
    scene.set_nodes_locked(new Uint8Array([2]), new BigUint64Array([instance]), true)
    expectBlocked(setup(scene), 0.5, 'Locked')
    scene.free()
  })

  it('is red when a locked group holds another copy of the shape', () => {
    const scene = new Scene()
    const instance = component(scene, box(scene))
    const other = scene.place_instance(scene.instance_def(instance)!, identityAt(3))
    const group = scene.group_nodes(new Uint8Array([2]), new BigUint64Array([other]))
    scene.set_nodes_locked(new Uint8Array([1]), new BigUint64Array([group]), true)
    expectBlocked(setup(scene), 0.5, 'locked group')
    scene.free()
  })

  it('is red when it sits in a closed group', () => {
    const scene = new Scene()
    const instance = component(scene, box(scene))
    scene.group_nodes(new Uint8Array([2]), new BigUint64Array([instance]))
    const s = setup(scene)
    // The Viewport's rule: the placement is not directly selectable.
    s.tool.setPlacementEligibility(() => false)
    expectBlocked(s, 0.5, 'inside a group')
    scene.free()
  })

  it('says a component or solid in a closed group inside the open group is inside a group', () => {
    for (const kind of ['component', 'solid'] as const) {
      const scene = new Scene()
      const inner = kind === 'component' ? component(scene, box(scene)) : box(scene)
      const ref = kind === 'component' ? 2 : 0
      const nested = scene.group_nodes(new Uint8Array([ref]), new BigUint64Array([inner]))
      scene.open_group_session(scene.group_nodes(new Uint8Array([1, 0]), new BigUint64Array([nested, box(scene, 3)])))
      const s = setup(scene)
      // The Viewport's rule: what sits in a closed group is not picked for itself.
      s.tool.setPlacementEligibility(() => false)
      s.tool.setFaceEligibility((object) => scene.node_parent(0, object) === undefined)
      expectBlocked(s, 0.5, 'inside a group')
      scene.free()
    }
  })

  it('is red on a part of a component inside the component', () => {
    const scene = new Scene()
    const inner = component(scene, box(scene))
    scene.make_component(new Uint8Array([2, 0]), new BigUint64Array([inner, box(scene, 3)]))
    expectBlocked(setup(scene), 0.5, 'double-click it to edit the component')
    scene.free()
  })

  it('is red outside an open group, and on another copy of the component being edited', () => {
    for (const open of ['group', 'sibling'] as const) {
      const scene = new Scene()
      const instance = component(scene, box(scene))
      if (open === 'group') {
        scene.open_group_session(scene.group_nodes(new Uint8Array([0]), new BigUint64Array([box(scene, 3)])))
      } else {
        scene.place_instance(scene.instance_def(instance)!, identityAt(3))
        scene.open_explode_session(instance)
      }
      expectBlocked(setup(scene), open === 'group' ? 0.5 : 3.5, 'press Esc to finish')
      scene.free()
    }
  })

  it('is red outside the component entered for editing', () => {
    const scene = new Scene()
    const instance = component(scene, box(scene))
    box(scene, 3)
    const s = setup(scene, { kind: 'instance', id: instance, component: scene.instance_def(instance)! })
    expectBlocked(s, 3.5, 'press Esc to step out')
    scene.free()
  })
})
