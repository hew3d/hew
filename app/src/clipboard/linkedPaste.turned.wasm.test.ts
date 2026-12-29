/**
 * A plain Object or group has no pose, so a source turned, mirrored or
 * scaled after Copy must still paste as it was copied. A stretch stays, as a
 * component's edits reach its copies; a change that hides the turn must not
 * paste linked at all.
 */
import { readFile } from 'node:fs/promises'
import { resolve } from 'node:path'
import { beforeAll, describe, expect, it, vi } from 'vitest'
import init, { Scene } from '../wasm/pkg/wasm_api.js'
import type { Scene as WasmScene } from '../wasm/loader'
import { canLinkNow, linkedGhostParts, pasteLinkedCopies, recordLinkNodes } from './linkedPaste'
import type { LinkSource } from './modelClipboard'

beforeAll(async () => {
  await init({ module_or_path: await readFile(resolve(process.cwd(), 'src/wasm/pkg/wasm_api_bg.wasm')) })
})

/** A box from (x0, y0, 0), `dx` by `dy` by `dz`. */
function box(scene: Scene, x0: number, y0: number, dx: number, dy: number, dz: number): bigint {
  const s = scene.begin_sketch_on_plane(0, 0, 0, 0, 0, 1)
  const c = [[x0, y0], [x0 + dx, y0], [x0 + dx, y0 + dy], [x0, y0 + dy]]
  for (let i = 0; i < 4; i++) {
    const [a, b] = [c[i], c[(i + 1) % 4]]
    scene.sketch_add_segment(s, a[0], a[1], 0, b[0], b[1], 0)
  }
  return scene.extrude_region(s, Array.from(scene.sketch_regions(s))[0], dz)
}

const KIND = { object: 0, group: 1, instance: 2 } as const
type Nodes = LinkSource['nodes']

/** `inner` then `outer`, both row-major 3×4. */
function compose(inner: Float64Array, outer: Float64Array): Float64Array {
  return Float64Array.from({ length: 12 }, (_, k) => {
    const [r, c] = [Math.floor(k / 4), k % 4]
    const linear = [0, 1, 2].reduce((s, j) => s + outer[4 * r + j] * inner[4 * j + c], 0)
    return c === 3 ? linear + outer[4 * r + 3] : linear
  })
}

const round = (v: number) => Math.round(v * 1000) / 1000 + 0
/** World bounds of every solid under a pasted placement. */
function placed(scene: Scene, instance: bigint): number[][] {
  const pose = scene.instance_pose(instance)!
  const locals = scene.instance_expanded_local_poses(instance)
  return Array.from(scene.instance_expanded_members(instance), (o, i) =>
    Array.from(scene.object_bounds(o, compose(locals.slice(12 * i, 12 * i + 12), pose)), round),
  ).sort((a, b) => a.join().localeCompare(b.join()))
}

/** Copy `nodes`, apply `change`, paste in place. */
function copyThenPaste(scene: Scene, nodes: Nodes, change: () => void) {
  const kinds = Uint8Array.from(nodes.map((n) => KIND[n.kind]))
  const ids = BigUint64Array.from(nodes.map((n) => n.id))
  const copyAffine = Array.from(scene.extract_item_placement(kinds, ids)!)
  const recorded = recordLinkNodes(scene as unknown as WasmScene, nodes)
  change()
  const linkable = canLinkNow(scene as unknown as WasmScene, recorded)
  return {
    linkable,
    recorded,
    copyAffine,
    paste: () => pasteLinkedCopies(scene as unknown as WasmScene, recorded, copyAffine, copyAffine).result.rootIds,
  }
}

/** Quarter turn about the vertical line through (cx, cy), then a move. */
const turn = (cx: number, cy: number, dx = 0) =>
  Float64Array.of(0, -1, 0, cx + cy + dx, 1, 0, 0, cy - cx, 0, 0, 1, 0)

describe('a plain solid changed after Copy', () => {
  const LONG = [[0, 0, 0, 2, 0.5, 0.5]]

  it.each([
    ['turned about its middle', turn(1, 0.25)],
    ['turned and moved', turn(1, 0.25, 7)],
    ['tipped over', Float64Array.of(0, 0, 1, 3, 0, 1, 0, 0, -1, 0, 0, 4)],
    ['mirrored', Float64Array.of(-1, 0, 0, 9, 0, 1, 0, 0, 0, 0, 1, 0)],
    ['scaled evenly', Float64Array.of(3, 0, 0, 1, 0, 3, 0, 2, 0, 0, 3, 0)],
  ])('%s, pastes as it was copied', (_name, move) => {
    const scene = new Scene()
    const object = box(scene, 0, 0, 2, 0.5, 0.5)
    const c = copyThenPaste(scene, [{ kind: 'object', id: object }], () => scene.transform_object(object, move))
    expect(c.linkable).toBe(true)
    const [copy] = c.paste()
    expect(placed(scene, copy)).toEqual(LONG)
  })

  it('a cube turned a quarter turn keeps its painted face where it was', () => {
    const scene = new Scene()
    const object = box(scene, 0, 0, 1, 1, 1)
    const c = copyThenPaste(scene, [{ kind: 'object', id: object }], () => scene.transform_object(object, turn(0.5, 0.5)))
    const [copy] = c.paste()
    // Back exactly: the pose is the quarter turn's inverse, not the identity.
    const pose = Array.from(scene.instance_pose(copy)!, round)
    expect(pose).toEqual([0, 1, 0, 0, -1, 0, 0, 1, 0, 0, 1, 0])
  })

  it('turned: the ghost is turned back too', () => {
    const scene = new Scene()
    const object = box(scene, 0, 0, 1, 1, 1)
    const c = copyThenPaste(scene, [{ kind: 'object', id: object }], () => scene.transform_object(object, turn(0.5, 0.5)))
    const parts = linkedGhostParts(scene as unknown as WasmScene, c.recorded, c.copyAffine, 'n')!
    expect(parts[0].move).not.toBeNull()
  })

  it('a group with several members turns back as one', () => {
    const scene = new Scene()
    const a = box(scene, 0, 0, 2, 0.5, 0.5)
    const inner = box(scene, 0, 2, 1, 0.5, 1)
    const instance = scene.make_component(Uint8Array.of(0), BigUint64Array.of(inner))
    const group = scene.group_nodes(Uint8Array.of(0, 2), BigUint64Array.of(a, instance))
    const c = copyThenPaste(scene, [{ kind: 'group', id: group }], () => scene.transform_group(group, turn(5, 5)))
    expect(c.linkable).toBe(true)
    const [copy] = c.paste()
    expect(placed(scene, copy)).toEqual([[0, 0, 0, 2, 0.5, 0.5], [0, 2, 0, 1, 2.5, 1]])
  })

  it.each([
    ['stretched one way', Float64Array.of(2, 0, 0, 0, 0, 1, 0, 0, 0, 0, 1, 0), [[0, 0, 0, 4, 0.5, 0.5]]],
    ['turned, then stretched', Float64Array.of(0, -3, 0, 5, 1, 0, 0, 0, 0, 0, 1, 0), [[-2, -0.5, 0, 4, 1, 0.5]]],
  ])('%s, keeps the stretch at the copied turn', (name, move, expected) => {
    const scene = new Scene()
    const object = box(scene, 0, 0, 2, 0.5, 0.5)
    const c = copyThenPaste(scene, [{ kind: 'object', id: object }], () => scene.transform_object(object, move))
    expect(c.linkable).toBe(true)
    const [copy] = c.paste()
    const [b] = placed(scene, copy)
    // The copied bottom center, and the long side still along x.
    expect([(b[0] + b[3]) / 2, (b[1] + b[4]) / 2, b[2]]).toEqual([1, 0.25, 0])
    const size = (bb: number[]) => [bb[3] - bb[0], bb[4] - bb[1], bb[5] - bb[2]].map(round)
    expect(size(b)).toEqual(name === 'stretched one way' ? size(expected[0]) : [2, 1.5, 0.5])
  })

  it('sheared, does not paste linked', () => {
    const scene = new Scene()
    const object = box(scene, 0, 0, 2, 0.5, 0.5)
    const shear = Float64Array.of(1, 0.5, 0, 0, 0, 1, 0, 0, 0, 0, 1, 0)
    const c = copyThenPaste(scene, [{ kind: 'object', id: object }], () => scene.transform_object(object, shear))
    expect(c.linkable).toBe(false)
    const depth = scene.undo_depth()
    expect(c.paste).toThrow()
    expect(scene.undo_depth()).toBe(depth)
  })

  it('a group with one member moved, does not paste linked', () => {
    const scene = new Scene()
    const a = box(scene, 0, 0, 2, 0.5, 0.5)
    const b = box(scene, 0, 2, 1, 0.5, 1)
    const group = scene.group_nodes(Uint8Array.of(0, 0), BigUint64Array.of(a, b))
    const c = copyThenPaste(scene, [{ kind: 'group', id: group }], () => {
      scene.open_group_session(group)
      scene.transform_object(b, turn(0.5, 2.25, 3))
      scene.close_group_session()
    })
    expect(c.linkable).toBe(false)
  })

  it('untouched, pastes in place at an exact identity', () => {
    const scene = new Scene()
    const object = box(scene, 100.1, 0, 2, 0.5, 0.5)
    const c = copyThenPaste(scene, [{ kind: 'object', id: object }], () => {})
    const [copy] = c.paste()
    expect(Array.from(scene.instance_pose(copy)!)).toEqual([1, 0, 0, 0, 0, 1, 0, 0, 0, 0, 1, 0])
  })
})

/** Turn of `deg` about the vertical line through (cx, cy). */
function spin(deg: number, cx = 1, cy = 0.25): Float64Array {
  const [c, s] = [Math.cos((deg * Math.PI) / 180), Math.sin((deg * Math.PI) / 180)]
  return Float64Array.of(c, -s, 0, cx - c * cx + s * cy, s, c, 0, cy - s * cx - c * cy, 0, 0, 1, 0)
}

/** Push the face looking along (nx, ny, 0) out by `dist`. */
function pushSide(scene: Scene, object: bigint, deg: number, dist: number, reach: number) {
  const [c, s] = [Math.cos((deg * Math.PI) / 180), Math.sin((deg * Math.PI) / 180)]
  const b = scene.object_bounds(object)
  const [mx, my] = [(b[0] + b[3]) / 2, (b[1] + b[4]) / 2]
  const hit = scene.pick_face(mx + reach * c, my + reach * s, 0.25, -c, -s, 0)!
  const face = hit.face()
  hit.free()
  scene.push_pull(object, face, dist).free()
}

/** The bounds of the 2 × 0.5 × 0.5 box grown to `long`, turned `deg` about
 *  its bottom center at (1, 0.25). */
function turnedBounds(long: number, deg: number): number[] {
  const [c, s] = [Math.abs(Math.cos((deg * Math.PI) / 180)), Math.abs(Math.sin((deg * Math.PI) / 180))]
  const [hx, hy] = [(long * c + 0.5 * s) / 2, (long * s + 0.5 * c) / 2]
  return [1 - hx, 0.25 - hy, 0, 1 + hx, 0.25 + hy, 0.5].map(round)
}

describe('a solid already turned at Copy, then stretched along its own side', () => {
  it.each([1, 30, 45, 90])('turned %d degrees: a pushed side pastes linked at the copied turn', (deg) => {
    const scene = new Scene()
    const object = box(scene, 0, 0, 2, 0.5, 0.5)
    scene.transform_object(object, spin(deg))
    const c = copyThenPaste(scene, [{ kind: 'object', id: object }], () => pushSide(scene, object, deg, 1, 5))
    expect(c.linkable).toBe(true)
    const [copy] = c.paste()
    expect(placed(scene, copy)).toEqual([turnedBounds(3, deg)])
  })

  it.each([[0, 30], [30, 15], [45, -100]])('copied at %d, turned %d more and pushed: the copied turn', (at, more) => {
    const scene = new Scene()
    const object = box(scene, 0, 0, 2, 0.5, 0.5)
    scene.transform_object(object, spin(at))
    const c = copyThenPaste(scene, [{ kind: 'object', id: object }], () => {
      scene.transform_object(object, spin(more))
      pushSide(scene, object, at + more, 1, 5)
    })
    expect(c.linkable).toBe(true)
    const [copy] = c.paste()
    expect(placed(scene, copy)).toEqual([turnedBounds(3, at)])
  })

  it('sheared along its own sides, does not paste linked', () => {
    const scene = new Scene()
    const object = box(scene, 0, 0, 2, 0.5, 0.5)
    scene.transform_object(object, spin(30))
    const shear = compose(compose(spin(-30), Float64Array.of(1, 0.5, 0, 0, 0, 1, 0, 0, 0, 0, 1, 0)), spin(30))
    const c = copyThenPaste(scene, [{ kind: 'object', id: object }], () => scene.transform_object(object, shear))
    expect(c.linkable).toBe(false)
  })

  it('turned, then stretched across the turn, does not paste linked', () => {
    const scene = new Scene()
    const object = box(scene, 0, 0, 2, 0.5, 0.5)
    const c = copyThenPaste(scene, [{ kind: 'object', id: object }], () => {
      scene.transform_object(object, spin(30))
      scene.transform_object(object, Float64Array.of(2, 0, 0, 0, 0, 1, 0, 0, 0, 0, 1, 0))
    })
    expect(c.linkable).toBe(false)
  })
})

/** A stadium: two straight walls joined by half circles, extruded. */
function stadium(scene: Scene): bigint {
  const s = scene.begin_sketch_on_plane(0, 0, 0, 0, 0, 1)
  const line = (a: number[], b: number[]) => scene.sketch_add_segment(s, a[0], a[1], 0, b[0], b[1], 0).free()
  const half = (cx: number, from: number) => {
    scene.sketch_begin_curve_with(s, cx, 0.5, 0, 0.5)
    const at = (i: number) => {
      const t = from + (Math.PI * i) / 8
      return [cx + 0.5 * Math.cos(t), 0.5 + 0.5 * Math.sin(t)]
    }
    for (let i = 0; i < 8; i++) line(at(i), at(i + 1))
    scene.sketch_end_curve(s)
  }
  line([0, 0], [2, 0])
  half(2, -Math.PI / 2)
  line([2, 1], [0, 1])
  half(0, Math.PI / 2)
  return scene.extrude_region(s, Array.from(scene.sketch_regions(s))[0], 1)
}

/** Every live edge handle of `object`. */
function edgesOf(scene: Scene, object: bigint): bigint[] {
  const out: bigint[] = []
  for (let v = 1n; v < 8n; v += 2n) {
    for (let i = 1n; i < 600n; i++) {
      const e = (v << 32n) | i
      if (scene.edge_endpoints(object, e) !== undefined) out.push(e)
    }
  }
  return out
}

describe('a solid whose edges changed class, or are drawn as a cage', () => {
  it('a creased joint after Copy still pastes linked, turned back', () => {
    const scene = new Scene()
    const object = stadium(scene)
    const joint = edgesOf(scene, object).find((e) => scene.edge_smoothness(object, e) === 1)!
    expect(joint).toBeDefined()
    const bounds = Array.from(scene.object_bounds(object), round)
    const c = copyThenPaste(scene, [{ kind: 'object', id: object }], () => {
      scene.set_crease(object, BigUint64Array.from([joint]), true).free()
      scene.transform_object(object, turn(1, 0.5, 4))
    })
    expect(c.linkable).toBe(true)
    const [copy] = c.paste()
    expect(placed(scene, copy)).toEqual([bounds])
  })

  it('a creased joint, mirrored, pastes linked', () => {
    const scene = new Scene()
    const object = stadium(scene)
    const bounds = Array.from(scene.object_bounds(object), round)
    const c = copyThenPaste(scene, [{ kind: 'object', id: object }], () =>
      scene.transform_object(object, Float64Array.of(-1, 0, 0, 9, 0, 1, 0, 0, 0, 0, 1, 0)))
    expect(c.linkable).toBe(true)
    const [copy] = c.paste()
    expect(placed(scene, copy)).toEqual([bounds])
  })

  it.each([1, 2])('a Smooth %d object pastes linked, unchanged or turned', (level) => {
    for (const change of [false, true]) {
      const scene = new Scene()
      const object = box(scene, 0, 0, 1, 1, 1)
      scene.set_smooth_level(object, level).free()
      const bounds = Array.from(scene.object_bounds(object), round)
      const c = copyThenPaste(scene, [{ kind: 'object', id: object }], () => {
        if (change) scene.transform_object(object, turn(0.5, 0.5, 4))
      })
      expect(c.linkable).toBe(true)
      const [copy] = c.paste()
      expect(placed(scene, copy)).toEqual([bounds])
    }
  })
})

describe('a face painted after Copy', () => {
  it('leaves the edges paired: the solid pastes linked, turned back', () => {
    const scene = new Scene()
    const object = stadium(scene)
    const bounds = Array.from(scene.object_bounds(object), round)
    const c = copyThenPaste(scene, [{ kind: 'object', id: object }], () => {
      const hit = scene.pick_face(1, 0.5, 5, 0, 0, -1)!
      scene.paint_face(object, hit.face(), scene.add_material('red', 255, 0, 0, 255))
      hit.free()
      scene.transform_object(object, turn(1, 0.5, 4))
    })
    expect(c.linkable).toBe(true)
    const [copy] = c.paste()
    expect(placed(scene, copy)).toEqual([bounds])
  })
})

describe('reading the shapes again', () => {
  it('a paste reads each shape once per document state, never a stale one', () => {
    const scene = new Scene()
    const object = box(scene, 0, 0, 2, 0.5, 0.5)
    const c = copyThenPaste(scene, [{ kind: 'object', id: object }], () => scene.transform_object(object, turn(1, 0.25, 3)))
    const meshes = vi.spyOn(scene, 'object_mesh')
    const wasm = scene as unknown as WasmScene
    // copyThenPaste has asked once already.
    expect(canLinkNow(wasm, c.recorded)).toBe(true)
    linkedGhostParts(wasm, c.recorded, c.copyAffine, 'n')
    expect(meshes).toHaveBeenCalledTimes(0)
    const shear = Float64Array.of(1, 0.5, 0, 0, 0, 1, 0, 0, 0, 0, 1, 0)
    scene.transform_object(object, shear)
    expect(canLinkNow(wasm, c.recorded)).toBe(false)
    scene.scene_undo().free()
    expect(canLinkNow(wasm, c.recorded)).toBe(true)
    c.paste()
    expect(meshes).toHaveBeenCalledTimes(2)
    meshes.mockRestore()
  })
})
