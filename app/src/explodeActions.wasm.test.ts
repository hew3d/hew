/**
 * P8: Explode and Ungroup over several selected items are ONE history step.
 * Runs against the real compiled wasm module (needs src/wasm/pkg built).
 * Contract for the implementation: a new module `./explodeActions` exporting
 *   ungroupGroups(scene, groupIds: bigint[]): void
 *   explodeInstances(scene, instanceIds: bigint[]): bigint[]   // all resulting object ids
 * each wrapping its kernel calls in one `inHistoryBracket`.
 */
import { readFile } from 'node:fs/promises'
import { resolve } from 'node:path'
import { fileURLToPath } from 'node:url'
import { beforeAll, describe, expect, it } from 'vitest'
import init, { Scene } from './wasm/pkg/wasm_api.js'
import { explodeInstances, ungroupGroups } from './explodeActions'

const __dirname = fileURLToPath(new URL('.', import.meta.url))

beforeAll(async () => {
  await init({ module_or_path: await readFile(resolve(__dirname, 'wasm/pkg/wasm_api_bg.wasm')) })
})

function makeBox(scene: Scene, x0: number, y0: number): bigint {
  const sketch = scene.begin_sketch_on_plane(0, 0, 0, 0, 0, 1)
  const c: Array<[number, number]> = [[x0, y0], [x0 + 1, y0], [x0 + 1, y0 + 1], [x0, y0 + 1]]
  for (let i = 0; i < 4; i++) {
    const [ax, ay] = c[i]
    const [bx, by] = c[(i + 1) % 4]
    scene.sketch_add_segment(sketch, ax, ay, 0, bx, by, 0)
  }
  return scene.extrude_region(sketch, Array.from(scene.sketch_regions(sketch))[0], 1)
}

describe('Ungroup several groups', () => {
  it('dissolves all of them in one undo step', () => {
    const scene = new Scene()
    const groups = [0, 3, 6].map((x) => scene.group_nodes(new Uint8Array([0, 0]), new BigUint64Array([makeBox(scene, x, 0), makeBox(scene, x, 2)])))
    const depth = scene.undo_depth()
    ungroupGroups(scene, groups)
    expect(scene.group_ids().length).toBe(0)
    expect(scene.undo_depth()).toBe(depth + 1)
    scene.scene_undo().free()
    expect(scene.group_ids().length).toBe(3)
    expect(scene.undo_depth()).toBe(depth)
  })
})

describe('Explode several components', () => {
  it('explodes all of them in one undo step', () => {
    const scene = new Scene()
    const inst = [0, 3, 6].map((x) => scene.make_component(new Uint8Array([0]), new BigUint64Array([makeBox(scene, x, 0)])))
    const depth = scene.undo_depth()
    const objects = explodeInstances(scene, inst)
    expect(objects.length).toBe(3)
    expect(scene.undo_depth()).toBe(depth + 1)
    scene.scene_undo().free()
    expect(scene.undo_depth()).toBe(depth)
    expect(scene.instance_ids().length).toBe(3)
  })
})

// ── D1 / D23 additions (track X): linked copies, nested selection, rollback ──

describe('Explode two linked copies of one component (D1)', () => {
  it('ends consistent in ONE history step with no throw', () => {
    const scene = new Scene()
    const box = makeBox(scene, 0, 0)
    const identity = (dx: number) => [1, 0, 0, dx, 0, 1, 0, 0, 0, 0, 1, 0]
    const made = scene.duplicate_selection_placements_linked(
      new Uint8Array([0]),
      new BigUint64Array([box]),
      new Float64Array([...identity(3), ...identity(6)]),
    )
    const inst = Array.from(scene.instance_ids())
    expect(inst.length).toBe(3)
    const depth = scene.undo_depth()
    let objects: bigint[] = []
    expect(() => {
      objects = explodeInstances(scene, inst)
    }).not.toThrow()
    // Both copies end up as plain objects: no live instance remains.
    expect(scene.instance_ids().length).toBe(0)
    expect(objects.length).toBe(3)
    expect(scene.undo_depth()).toBe(depth + 1)
    scene.scene_undo().free()
    expect(scene.undo_depth()).toBe(depth)
    expect(scene.instance_ids().length).toBe(3)
    void made
  })
  it('exploding only the two new copies (the original stays selected out) also does not throw', () => {
    const scene = new Scene()
    const box = makeBox(scene, 0, 0)
    const identity = (dx: number) => [1, 0, 0, dx, 0, 1, 0, 0, 0, 0, 1, 0]
    const made = JSON.parse(
      scene.duplicate_selection_placements_linked(new Uint8Array([0]), new BigUint64Array([box]), new Float64Array([...identity(3), ...identity(6)])),
    ) as { nodes: Array<{ id: string }> }
    const copies = made.nodes.map((n) => BigInt(n.id))
    const depth = scene.undo_depth()
    expect(() => explodeInstances(scene, copies)).not.toThrow()
    expect(scene.undo_depth()).toBe(depth + 1)
  })
})

describe('Ungroup a selection holding a group nested in another selected group (D23)', () => {
  it('dissolves both in one undo step', () => {
    const scene = new Scene()
    const inner = scene.group_nodes(new Uint8Array([0, 0]), new BigUint64Array([makeBox(scene, 0, 0), makeBox(scene, 0, 2)]))
    const outer = scene.group_nodes(new Uint8Array([1, 0]), new BigUint64Array([inner, makeBox(scene, 3, 0)]))
    const depth = scene.undo_depth()
    expect(() => ungroupGroups(scene, [outer, inner])).not.toThrow()
    expect(scene.group_ids().length).toBe(0)
    expect(scene.undo_depth()).toBe(depth + 1)
    scene.scene_undo().free()
    expect(scene.group_ids().length).toBe(2)
    expect(scene.undo_depth()).toBe(depth)
  })
})

describe('A mid-list failure rolls the bracket back (D23)', () => {
  it('Ungroup: one undo-free restore, nothing half done', () => {
    const scene = new Scene()
    const groups = [0, 3].map((x) => scene.group_nodes(new Uint8Array([0, 0]), new BigUint64Array([makeBox(scene, x, 0), makeBox(scene, x, 2)])))
    const depth = scene.undo_depth()
    expect(() => ungroupGroups(scene, [groups[0], 999999n, groups[1]])).toThrow()
    expect(scene.group_ids().length).toBe(2)
    expect(scene.undo_depth()).toBe(depth)
  })
  it('Explode: a stale id mid-list leaves the document as it was, one undo restores nothing extra', () => {
    const scene = new Scene()
    const inst = [0, 3].map((x) => scene.make_component(new Uint8Array([0]), new BigUint64Array([makeBox(scene, x, 0)])))
    const depth = scene.undo_depth()
    expect(() => explodeInstances(scene, [inst[0], 999999n, inst[1]])).toThrow()
    expect(scene.instance_ids().length).toBe(2)
    expect(scene.undo_depth()).toBe(depth)
    // Also: a bracket that failed leaves the next action working normally.
    expect(explodeInstances(scene, inst).length).toBe(2)
    expect(scene.undo_depth()).toBe(depth + 1)
  })
})
