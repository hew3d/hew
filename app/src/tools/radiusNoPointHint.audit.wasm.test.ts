/**
 * The ray misses the gesture's plane above the horizon too, not only seen
 * edge-on, so the readout must not name an edge-on view.
 */
import { readFile } from 'node:fs/promises'
import { resolve } from 'node:path'
import { fileURLToPath } from 'node:url'
import * as THREE from 'three'
import { beforeAll, describe, expect, it, vi } from 'vitest'
import init, { Scene } from '../wasm/pkg/wasm_api.js'
import { CircleTool } from './CircleTool'
import { PolygonTool } from './PolygonTool'
import type { Scene as WasmScene } from '../wasm/loader'
import { down, on } from './staleGesture.kit'

beforeAll(async () => {
  const here = fileURLToPath(new URL('.', import.meta.url))
  await init({ module_or_path: await readFile(resolve(here, '../wasm/pkg/wasm_api_bg.wasm')) })
})

describe.each(['Circle', 'Polygon'])('%s pointer above the horizon', (name) => {
  it('asks for a point on the plane', () => {
    const s = new Scene() as unknown as WasmScene
    const shown = vi.fn()
    const tool = name === 'Circle'
      ? new CircleTool(s, new THREE.Group(), vi.fn(), vi.fn(), vi.fn(), shown)
      : new PolygonTool(s, new THREE.Group(), vi.fn(), vi.fn(), vi.fn(), shown, vi.fn())
    tool.onPointerDown(on(0, 0, 0, 'ground'), down(0, 0))
    tool.onPointerMove(null, { origin: [0, 0, 5], direction: [0, 1, 0.5] })
    const last = String(shown.mock.calls.at(-1)?.[0])
    expect(last).not.toMatch(/Edge-on/)
    expect(last).toMatch(/drawing plane/)
  })
})
