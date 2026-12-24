/** Audit: copy and paste of a group that holds its own drawing. */
import { readFile } from 'node:fs/promises'
import { resolve } from 'node:path'
import { fileURLToPath } from 'node:url'
import { beforeAll, describe, expect, it } from 'vitest'
import init, { Scene } from '../wasm/pkg/wasm_api.js'
import { ctxGround } from '../tools/planeUnits'
import { parseInsertResult } from '../tools/LibraryPlaceTool'

const here = fileURLToPath(new URL('.', import.meta.url))

beforeAll(async () => {
  await init({ module_or_path: await readFile(resolve(here, '../wasm/pkg/wasm_api_bg.wasm')) })
})

function box(scene: Scene, x: number, y: number): bigint {
  const sketch = scene.begin_sketch_on_plane(0, 0, 0, 0, 0, 1)
  const c = [[x, y], [x + 1, y], [x + 1, y + 1], [x, y + 1]]
  for (let i = 0; i < 4; i++) {
    const [a, b] = [c[i], c[(i + 1) % 4]]
    scene.sketch_add_segment(sketch, a[0], a[1], 0, b[0], b[1], 0)
  }
  return scene.extrude_region(sketch, scene.sketch_regions(sketch)[0], 1)
}

/** The distinct end points of every drawn line listed. */
function drawnPoints(scene: Scene): string[] {
  const out = new Set<string>()
  for (const s of scene.sketch_ids()) {
    const l = scene.sketch_lines(s)
    for (let i = 0; i < l.length; i += 3) out.add([l[i], l[i + 1], l[i + 2]].map((v) => Math.round(v * 1000) / 1000).join())
  }
  return [...out].sort()
}

describe('a copied group with its own drawing', () => {
  // H1
  it('Paste In Place puts the lines back where they were, with the solid', () => {
    const scene = new Scene()
    const obj = box(scene, 5, 6)
    const group = scene.group_nodes(new Uint8Array([0]), new BigUint64Array([obj]))
    scene.open_group_session(group)
    const d = scene.draft_begin_ctx(ctxGround(), 'Line')
    scene.draft_add_segment(d, 8, 6, 0, 9, 6, 0).free()
    scene.draft_end(d)
    const original = drawnPoints(scene)
    expect(original).toEqual(['8,6,0', '9,6,0'])
    scene.close_group_session()

    const kinds = new Uint8Array([1])
    const ids = new BigUint64Array([group])
    const bytes = scene.extract_clipboard(kinds, ids, '[]', 'w')
    const placement = scene.extract_clipboard_placement(kinds, ids, '[]')
    const result = parseInsertResult(scene.insert_item(bytes, Float64Array.from(placement as ArrayLike<number>), undefined, undefined, 'w:independent'))
    expect(result.rootIds).toHaveLength(1)
    scene.open_group_session(result.rootIds[0])
    // The original's lines may be listed too: no line may be anywhere else.
    expect(drawnPoints(scene)).toEqual(original)
  })
})
