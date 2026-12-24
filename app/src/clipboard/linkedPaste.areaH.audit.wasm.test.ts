/** Audit: linked paste, against the real kernel. */
import { readFile } from 'node:fs/promises'
import { resolve } from 'node:path'
import { fileURLToPath } from 'node:url'
import * as THREE from 'three'
import { beforeAll, describe, expect, it, vi } from 'vitest'
import init, { Scene } from '../wasm/pkg/wasm_api.js'
import type { Scene as WasmScene } from '../wasm/loader'
import { LibraryPlaceTool, parseInsertResult } from '../tools/LibraryPlaceTool'
import { pasteLinked, resolveLinkSource } from './linkedPaste'
import type { LinkSource } from './modelClipboard'

const here = fileURLToPath(new URL('.', import.meta.url))

beforeAll(async () => {
  await init({ module_or_path: await readFile(resolve(here, '../wasm/pkg/wasm_api_bg.wasm')) })
})

function box(scene: Scene, x: number, y: number, w = 1, h = 1): bigint {
  const sketch = scene.begin_sketch_on_plane(0, 0, 0, 0, 0, 1)
  const c = [[x, y], [x + w, y], [x + w, y + h], [x, y + h]]
  for (let i = 0; i < 4; i++) {
    const [a, b] = [c[i], c[(i + 1) % 4]]
    scene.sketch_add_segment(sketch, a[0], a[1], 0, b[0], b[1], 0)
  }
  return scene.extrude_region(sketch, scene.sketch_regions(sketch)[0], 1)
}

describe('linked paste into an open group', () => {
  // H7
  // H7: linked paste into an open group is held for a decision.
  it.fails('places the copy of an outside object instead of refusing the click', () => {
    const scene = new Scene()
    const outside = box(scene, 0, 0)
    const group = scene.group_nodes(new Uint8Array([0]), new BigUint64Array([box(scene, 5, 5)]))
    const source: LinkSource = { documentId: scene.ensure_document_id(), nonce: 'w', generation: 0, nodes: [{ kind: 'object', id: outside }] }
    const bytes = scene.extract_clipboard(new Uint8Array([0]), new BigUint64Array([outside]), '[]', 'w')
    scene.open_group_session(group)
    const before = scene.object_ids().length + scene.instance_ids().length
    const onToast = vi.fn()
    const onPlaced = vi.fn()
    const w = scene as unknown as WasmScene
    // The commit App.handlePaste arms for a default (linked) paste.
    const tool = new LibraryPlaceTool(
      w,
      new THREE.Group(),
      {
        bytes, sourceId: null, contentHash: null, origin: 'w', displayName: 'Pasted objects', ghost: new THREE.Group(), bboxMin: [0, 0, 0], bboxMax: [1, 1, 1],
        linkedCommit: (affine) => {
          const nodes = resolveLinkSource(w, source, 'w', 0)
          return nodes === null ? null : pasteLinked(w, nodes, null, affine).result
        },
      },
      onPlaced,
      vi.fn(),
      onToast,
    )
    tool.onPointerDown({ x: 10, y: 10, z: 0 } as never, { origin: [0, 0, 5], direction: [0, 0, -1] } as never)
    expect(onToast.mock.calls).toEqual([])
    expect(onPlaced).toHaveBeenCalledTimes(1)
    expect(scene.object_ids().length + scene.instance_ids().length).toBeGreaterThan(before)
  })
})

describe('linked paste after the source was turned', () => {
  // H17
  // H17: which orientation the copy takes is undecided.
  it.fails('places what the ghost showed', () => {
    const scene = new Scene()
    scene.make_component(new Uint8Array([0]), new BigUint64Array([box(scene, 0, 0, 2, 1)]))
    const [inst] = [...scene.instance_ids()]
    const kinds = new Uint8Array([2])
    const ids = new BigUint64Array([inst])
    const bytes = scene.extract_clipboard(kinds, ids, '[]', 'w')
    const placement = Array.from(scene.extract_clipboard_placement(kinds, ids, '[]') as ArrayLike<number>)
    // A quarter turn of the source after Copy.
    scene.transform_selection(kinds, ids, new BigUint64Array(0), new Float64Array([0, -1, 0, 0, 1, 0, 0, 0, 0, 0, 1, 0]))

    const affine = new Float64Array([1, 0, 0, 10, 0, 1, 0, 10, 0, 0, 1, 0])
    // The ghost's content, placed where the ghost stood.
    const ghostScene = new Scene()
    const ghostBytes = scene.clipboard_paste_preview(bytes, 'w') ?? bytes
    const ghost = parseInsertResult(ghostScene.insert_item(ghostBytes, affine))
    const size = (s: Scene, instance: bigint): number[] => {
      const pose = s.instance_pose(instance)!
      const members = s.component_member_objects(s.instance_def(instance)!)
      const b = s.object_bounds(members[0], pose)
      return [b[3] - b[0], b[4] - b[1]].map((v) => Math.round(v * 1000) / 1000)
    }
    const shown = size(ghostScene, ghost.rootIds[0])

    const { result } = pasteLinked(scene as unknown as WasmScene, [{ kind: 'instance', id: inst }], placement, affine)
    expect(size(scene, result.rootIds[0])).toEqual(shown)
  })
})
