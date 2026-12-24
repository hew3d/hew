/** `pasteLinkedCopies` and `linkedPastePreview`, against the real kernel. */

import { readFile } from 'node:fs/promises'
import { resolve } from 'node:path'
import { beforeAll, describe, expect, it } from 'vitest'
import init, { Scene } from '../wasm/pkg/wasm_api.js'
import { linkedPastePreview, pasteLinkedCopies } from './linkedPaste'

beforeAll(async () => {
  await init({ module_or_path: await readFile(resolve(process.cwd(), 'src/wasm/pkg/wasm_api_bg.wasm')) })
})

function makeBox(scene: Scene, x0: number): bigint {
  const s = scene.begin_sketch_on_plane(0, 0, 0, 0, 0, 1)
  const c = [[x0, 0], [x0 + 1, 0], [x0 + 1, 1], [x0, 1]]
  for (let i = 0; i < 4; i++) {
    const [a, b] = [c[i], c[(i + 1) % 4]]
    scene.sketch_add_segment(s, a[0], a[1], 0, b[0], b[1], 0)
  }
  return scene.extrude_region(s, Array.from(scene.sketch_regions(s))[0], 1)
}

function component(scene: Scene): bigint {
  scene.make_component(Uint8Array.of(0), BigUint64Array.of(makeBox(scene, 0)))
  const inst = scene.instance_ids()[0]
  scene.set_node_name(2, inst, 'Door A')
  scene.add_node_tag(2, inst, ['Roof'])
  scene.add_node_tag(2, inst, ['Site', 'North'])
  return inst
}

const at = (dx: number) => Float64Array.of(1, 0, 0, dx, 0, 1, 0, 0, 0, 0, 1, 0)

describe('pasteLinkedCopies', () => {
  it('carries the name and every tag, as one undo step', () => {
    const scene = new Scene()
    const inst = component(scene)
    const depth = scene.undo_depth()
    const { result } = pasteLinkedCopies(scene, [{ kind: 'instance', id: inst }], null, at(5))
    const copy = result.rootIds[0]
    expect(scene.instance_def(copy)).toBe(scene.instance_def(inst))
    expect(scene.instance_name(copy)).toBe('Door A')
    expect(scene.node_tags(2, copy)).toEqual(['Roof', 'Site/North'])
    expect(scene.undo_depth()).toBe(depth + 1)
    scene.scene_undo().free()
    expect(Array.from(scene.instance_ids())).toEqual([inst])
    expect(scene.instance_name(inst)).toBe('Door A')
  })

  it('still pastes a locked component, which cannot be renamed or tagged', () => {
    const scene = new Scene()
    const inst = component(scene)
    scene.set_nodes_locked(Uint8Array.of(2), BigUint64Array.of(inst), true)
    const { result } = pasteLinkedCopies(scene, [{ kind: 'instance', id: inst }], null, at(5))
    expect(scene.instance_def(result.rootIds[0])).toBe(scene.instance_def(inst))
  })

  it('pastes a named, tagged loose object', () => {
    const scene = new Scene()
    const box = makeBox(scene, 0)
    scene.set_node_name(0, box, 'Leg')
    scene.add_node_tag(0, box, ['Roof'])
    const { result } = pasteLinkedCopies(scene, [{ kind: 'object', id: box }], null, at(5))
    expect(result.rootIds).toHaveLength(1)
    // The shared object keeps its own name and tag.
    expect(scene.object_name(box)).toBe('Leg')
    expect(scene.node_tags(0, box)).toEqual(['Roof'])
  })
})

describe('linkedPastePreview', () => {
  it('reports where the live nodes sit, and changes nothing', () => {
    const scene = new Scene()
    const box = makeBox(scene, 4)
    const depth = scene.undo_depth()
    const preview = linkedPastePreview(scene, [{ kind: 'object', id: box }], 'w')
    expect(preview?.placement).toEqual([1, 0, 0, 4.5, 0, 1, 0, 0.5, 0, 0, 1, 0])
    expect(preview!.bytes.length).toBeGreaterThan(0)
    expect(scene.undo_depth()).toBe(depth)
  })

  it('is null when the nodes are gone', () => {
    const scene = new Scene()
    const box = makeBox(scene, 4)
    scene.delete_selection(Uint8Array.of(0), BigUint64Array.of(box))
    expect(linkedPastePreview(scene, [{ kind: 'object', id: box }], 'w')).toBeNull()
  })
})
