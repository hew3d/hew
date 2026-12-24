/**
 * Audit tests (area G): what rides inside a copied group, through the real
 * kernel, along the App's Cut then Paste In Place route.
 */

import { readFile } from 'node:fs/promises'
import { resolve } from 'node:path'
import { beforeAll, describe, expect, it } from 'vitest'
import init, { Scene } from '../wasm/pkg/wasm_api.js'
import { ctxGround } from '../tools/planeUnits'

beforeAll(async () => {
  await init({ module_or_path: await readFile(resolve(process.cwd(), 'src/wasm/pkg/wasm_api_bg.wasm')) })
})

const NONCE = 'window-test'

function makeBox(scene: Scene, x0: number): bigint {
  const s = scene.begin_sketch_on_plane(0, 0, 0, 0, 0, 1)
  const c = [[x0, 0], [x0 + 1, 0], [x0 + 1, 1], [x0, 1]]
  for (let i = 0; i < 4; i++) {
    const [a, b] = [c[i], c[(i + 1) % 4]]
    scene.sketch_add_segment(s, a[0], a[1], 0, b[0], b[1], 0)
  }
  return scene.extrude_region(s, Array.from(scene.sketch_regions(s))[0], 1)
}

/** Cut `group` and Paste In Place; returns the pasted group. */
function cutAndPasteInPlace(scene: Scene, group: bigint): bigint {
  const kinds = Uint8Array.of(1)
  const ids = BigUint64Array.of(group)
  const bytes = scene.extract_clipboard(kinds, ids, '[]', NONCE)
  const at = Float64Array.from(scene.extract_clipboard_placement(kinds, ids, '[]')!)
  scene.delete_selection(kinds, ids)
  const report = scene.insert_item(bytes, at, undefined, undefined, NONCE) as { rootIds: string[] }
  return BigInt(report.rootIds[0])
}

describe('a copied group keeps its contents where they were', () => {
  it('G2: lines drawn inside the group paste back in place', () => {
    const scene = new Scene()
    const group = scene.group_nodes(Uint8Array.of(0, 0), BigUint64Array.of(makeBox(scene, 5), makeBox(scene, 8)))
    const earlier = new Set(scene.sketch_ids())
    scene.open_group_session(group)
    const draft = scene.draft_begin_ctx(ctxGround(), 'Line')
    scene.draft_add_segment(draft, 5, 3, 0, 6, 3, 0)
    scene.draft_end(draft)
    scene.close_group_session()
    const drawn = Array.from(scene.sketch_ids()).filter((s) => !earlier.has(s))
    expect(drawn).toHaveLength(1)
    const points = (s: bigint) => Array.from(scene.sketch_lines(s)).map((v) => Math.round(v * 1e4) / 1e4)
    const original = points(drawn[0])
    const before = new Set(scene.sketch_ids())

    cutAndPasteInPlace(scene, group)

    const pasted = Array.from(scene.sketch_ids()).filter((s) => !before.has(s))
    expect(pasted).toHaveLength(1)
    expect(points(pasted[0])).toEqual(original)
  })

  it('G3: a hidden component inside the group pastes back in place', () => {
    const scene = new Scene()
    scene.make_component(Uint8Array.of(0), BigUint64Array.of(makeBox(scene, 8)))
    const inst = scene.instance_ids()[0]
    const group = scene.group_nodes(Uint8Array.of(0, 2), BigUint64Array.of(makeBox(scene, 5), inst))
    scene.set_node_user_hidden(2, inst, true)
    const original = Array.from(scene.instance_pose(inst)!)

    const pasted = cutAndPasteInPlace(scene, group)

    const member = scene.group_members(pasted).find((m) => m.kind === 'instance')!
    expect(Array.from(scene.instance_pose(member.id)!)).toEqual(original)
  })
})
