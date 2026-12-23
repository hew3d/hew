/**
 * Linked-copy shape notices through the REAL compiled wasm module: a smooth
 * level is a shape edit (it changes the mesh every copy shows), so editing it
 * on one copy while a sibling is scaled must raise the shape notice. The
 * history entry for it is `set-attribute`, which the shape rule treats as
 * keeping the shape.
 */

import { readFile } from 'node:fs/promises'
import { resolve } from 'node:path'
import { act, renderHook } from '@testing-library/react'
import { beforeAll, beforeEach, describe, expect, it, vi } from 'vitest'
import init, { Scene } from './wasm/pkg/wasm_api.js'
import { useLinkedCopyNotices, type LinkedNoticeHost } from './useLinkedCopyNotices'
import { setSmoothLevel } from './panels/smoothActions'
import { parseLinkedResult } from './viewport/linkedWraps'
import type { NodeRef } from './panels/treeModel'

beforeAll(async () => {
  const wasmBytes = await readFile(resolve(process.cwd(), 'src/wasm/pkg/wasm_api_bg.wasm'))
  await init({ module_or_path: wasmBytes })
})

beforeEach(() => {
  window.localStorage.clear()
})

/** An axis-aligned box [x0,x1] x [y0,y1] standing `height` tall on the ground. */
function makeBox(scene: Scene, x0: number, x1: number, y0: number, y1: number, height: number): bigint {
  const sketch = scene.begin_sketch_on_plane(0, 0, 0, 0, 0, 1)
  const c: Array<[number, number]> = [[x0, y0], [x1, y0], [x1, y1], [x0, y1]]
  for (let i = 0; i < 4; i++) {
    const [ax, ay] = c[i]
    const [bx, by] = c[(i + 1) % 4]
    scene.sketch_add_segment(sketch, ax, ay, 0, bx, by, 0)
  }
  const regions = Array.from(scene.sketch_regions(sketch))
  return scene.extrude_region(sketch, regions[0], height)
}

const shift = (dx: number): Float64Array => new Float64Array([1, 0, 0, dx, 0, 1, 0, 0, 0, 0, 1, 0])
const scale = (s: number): Float64Array => new Float64Array([s, 0, 0, 0, 0, s, 0, 0, 0, 0, s, 0])

const inst = (id: bigint): NodeRef => ({ kind: 'instance', id })

/** Four linked copies of one box; the second is scaled up, so it is a scaled sibling. */
function fourCopiesOneScaled(scene: Scene): { entered: bigint; scaled: bigint; object: bigint } {
  const leg = makeBox(scene, 0, 1, 0, 1, 3)
  scene.set_node_name(0, leg, 'Leg')
  const result = parseLinkedResult(
    scene.duplicate_selection_array_linked(new Uint8Array([0]), new BigUint64Array([leg]), shift(2), 3),
  )
  const first = result.linked[0].instance
  const placements = [first, ...result.nodes.map((n) => n.id)]
  const scaled = placements[1]
  scene.transform_instance(scaled, scale(2))
  const def = scene.instance_def(placements[0])!
  const object = scene.component_member_objects(def)[0]
  return { entered: placements[0], scaled, object }
}

const flush = (): Promise<void> => act(async () => {
  await new Promise<void>((done) => setTimeout(done, 0))
})

describe('linked-copy shape notice after a smooth edit', () => {
  it('a smooth level set on a copy with a scaled sibling raises the shape notice', async () => {
    const scene = new Scene()
    const { entered, object } = fourCopiesOneScaled(scene)
    const show = vi.fn()
    const host: LinkedNoticeHost = {
      sceneRef: { current: scene as unknown as NonNullable<LinkedNoticeHost['sceneRef']['current']> },
      docGenerationRef: { current: 0 },
      activeContext: [inst(entered)],
      show,
      close: vi.fn(),
      write: (op) => { op(scene as unknown as Parameters<typeof op>[0]); return true },
      undo: vi.fn(),
      redo: vi.fn(),
      held: () => false,
    }
    const { result } = renderHook(() => useLinkedCopyNotices(host))

    // The first check takes the baseline shape of the copy entered.
    await flush()
    expect(show).not.toHaveBeenCalled()

    // A smooth level is a shape edit: the mesh every copy shows changes.
    setSmoothLevel(scene as unknown as Parameters<typeof setSmoothLevel>[0], [object], 1)
    act(() => { result.current.documentChanged() })
    await flush()

    expect(show).toHaveBeenCalledTimes(1)
    expect(show.mock.calls[0][0]).toMatch(/This also changed 3 copies, 1 of them a different size/)
  })
})
