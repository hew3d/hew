/**
 * A refused Line retype restores the document but leaves the tool rewound to
 * the retyped segment's start. The refusal is injected at `draft_end`;
 * everything else is the real compiled wasm module.
 */

import { readFile } from 'node:fs/promises'
import { resolve } from 'node:path'
import { fileURLToPath } from 'node:url'
import * as THREE from 'three'
import { beforeAll, describe, expect, it, vi } from 'vitest'
import init, { Scene } from '../wasm/pkg/wasm_api.js'
import { LineTool } from './LineTool'
import type { Scene as WasmScene } from '../wasm/loader'
import type { Ray } from '../viewport/math'
import type { Snap } from './types'

beforeAll(async () => {
  const here = fileURLToPath(new URL('.', import.meta.url))
  await init({ module_or_path: await readFile(resolve(here, '../wasm/pkg/wasm_api_bg.wasm')) })
})

const down = (x: number, y: number): Ray => ({ origin: [x, y, 10], direction: [0, 0, -1] })
const on = (x: number, y: number, z: number, kind: Snap['kind'] = 'face'): Snap => ({ x, y, z, kind })
/** Hover then click (x, y, z) from above. */
function click(tool: LineTool, x: number, y: number, z: number): void {
  tool.onPointerMove(on(x, y, z, 'ground'), down(x, y))
  tool.onPointerDown(on(x, y, z, 'ground'), down(x, y))
}

describe('Line, a retype the kernel refuses', () => {
  it('keeps the chain anchored at the end of the segment that stayed', () => {
    const scene = new Scene()
    const onToast = vi.fn()
    const tool = new LineTool(scene as unknown as WasmScene, new THREE.Group(), vi.fn(), onToast, vi.fn(), vi.fn())
    click(tool, 0, 0, 0)
    click(tool, 1, 0, 0)
    click(tool, 1, 1, 0)
    const steps = scene.history_memory().undo_steps()

    const end = vi.spyOn(scene, 'draft_end').mockImplementationOnce(() => {
      throw new Error('Refused: injected')
    })
    for (const key of ['3', 'Enter']) tool.onKey({ key } as KeyboardEvent)
    expect(end, 'the retype reached the kernel').toHaveBeenCalled()
    expect(onToast, 'the refusal was shown').toHaveBeenCalled()
    expect(scene.history_memory().undo_steps(), 'the document is restored').toBe(steps)

    const add = vi.spyOn(scene, 'draft_add_segment')
    click(tool, 2, 2, 0)
    const [, ax, ay, , bx, by] = add.mock.calls.at(-1) as unknown as [bigint, ...number[]]
    expect([ax, ay], 'the next segment starts where the kept one ends').toEqual([1, 1])
    expect(bx).toBeCloseTo(2, 3)
    expect(by).toBeCloseTo(2, 3)
  })
})
