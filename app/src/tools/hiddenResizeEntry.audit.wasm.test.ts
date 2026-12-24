/**
 * A plugin hold blanks the measurement box. A half-typed resize value must go
 * with it, or the next key extends a number no one can see.
 */
import { readFile } from 'node:fs/promises'
import { resolve } from 'node:path'
import { fileURLToPath } from 'node:url'
import * as THREE from 'three'
import { beforeAll, describe, expect, it, vi } from 'vitest'
import init, { Scene } from '../wasm/pkg/wasm_api.js'
import { OffsetTool } from './OffsetTool'
import { PushPullTool } from './PushPullTool'
import { LineTool } from './LineTool'
import { FollowMeTool } from './FollowMeTool'
import type { Scene as WasmScene } from '../wasm/loader'
import type { Snap } from './types'
import { down, on } from './staleGesture.kit'
import { pathAndProfile, pathRay, profileRay } from './followMeGesture.kit'
import { requiresPreview } from '../test/requiresPreview'

beforeAll(async () => {
  const here = fileURLToPath(new URL('.', import.meta.url))
  await init({ module_or_path: await readFile(resolve(here, '../wasm/pkg/wasm_api_bg.wasm')) })
})

interface Typed {
  onKey(ev: KeyboardEvent): void
  dropIdleEntry?(): void
}

/** Type 2, let a hold drop it, type 3: the box must show 3 alone. */
function typeAroundHold(tool: Typed, shown: ReturnType<typeof vi.fn>): string {
  tool.onKey({ key: '2' } as KeyboardEvent)
  expect(String(shown.mock.calls.at(-1)?.[0])).toContain('2')
  tool.dropIdleEntry?.()
  tool.onKey({ key: '3' } as KeyboardEvent)
  return String(shown.mock.calls.at(-1)?.[0])
}

function square(scene: Scene, side: number): void {
  const sketch = scene.begin_sketch_on_plane(0, 0, 0, 0, 0, 1)
  const c: Array<[number, number]> = [[0, 0], [side, 0], [side, side], [0, side]]
  for (let i = 0; i < 4; i++) {
    const a = c[i]
    const b = c[(i + 1) % 4]
    scene.sketch_add_segment(sketch, a[0], a[1], 0, b[0], b[1], 0)
  }
}

describe('a half-typed resize value and a plugin hold', () => {
  it('Offset drops it', () => {
    const scene = new Scene()
    square(scene, 4)
    const shown = vi.fn()
    const tool = new OffsetTool(scene as unknown as WasmScene, new THREE.Group(), vi.fn(), vi.fn(), vi.fn(), shown)
    tool.onPointerDown(null, down(2, 2))
    tool.onPointerMove(null, down(5, 2))
    tool.onPointerDown(null, down(5, 2))
    expect(typeAroundHold(tool, shown)).not.toContain('23')
  })

  it('Push/Pull drops it', () => {
    const scene = new Scene()
    square(scene, 1)
    const shown = vi.fn()
    const tool = new PushPullTool(scene as unknown as WasmScene, new THREE.Group(), vi.fn(), vi.fn(), shown)
    const snap = (z: number): Snap => ({ x: 0.5, y: 0.5, z, kind: 'face' })
    const from = { origin: [3, 0.5, 2] as [number, number, number], direction: [-2.5, 0, -2] as [number, number, number] }
    tool.onPointerMove(snap(0), from)
    tool.onPointerDown(snap(0), from)
    const up = { origin: [5.5, 0.5, 1] as [number, number, number], direction: [-1, 0, 0] as [number, number, number] }
    tool.onPointerMove(snap(1), up)
    tool.onPointerDown(snap(1), up)
    expect(scene.object_ids()).toHaveLength(1)
    expect(typeAroundHold(tool, shown)).not.toContain('23')
  })

  it('Line drops it after a dragged line', () => {
    const scene = new Scene()
    const shown = vi.fn()
    const tool = new LineTool(scene as unknown as WasmScene, new THREE.Group(), vi.fn(), vi.fn(), vi.fn(), shown)
    for (const x of [0, 1]) {
      tool.onPointerMove(on(x, 0, 0, 'ground'), down(x, 0))
      tool.onPointerDown(on(x, 0, 0, 'ground'), down(x, 0))
    }
    tool.onDragCommitted()
    expect(typeAroundHold(tool, shown)).not.toContain('23')
  })

  it('Follow Me drops it', (ctx) => {
    requiresPreview(ctx, 'follow-me-twist')
    const scene = new Scene()
    pathAndProfile(scene, 3)
    const shown = vi.fn()
    const tool = new FollowMeTool(scene as unknown as WasmScene, new THREE.Group(), vi.fn(), vi.fn(), shown, [])
    tool.onPointerDown(null, pathRay)
    tool.onPointerDown(null, profileRay)
    tool.onPointerUp(null, profileRay)
    expect(scene.object_ids()).toHaveLength(1)
    expect(typeAroundHold(tool, shown)).not.toContain('23')
  })
})
