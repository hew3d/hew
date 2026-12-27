/** Very small 3D Text through the REAL wasm module: dots and periods are
 *  real ink however small, so none may be dropped above 0.01 mm. */

import { readFile } from 'node:fs/promises'
import { resolve } from 'node:path'
import { fileURLToPath } from 'node:url'
import * as THREE from 'three'
import { beforeAll, describe, expect, it, vi } from 'vitest'
import init, { Scene } from '../wasm/pkg/wasm_api.js'
import type { Pt2 } from '../text/flatten'
import { TextPlaceTool } from './TextPlaceTool'

const __dirname = fileURLToPath(new URL('.', import.meta.url))

beforeAll(async () => {
  const wasmBytes = await readFile(resolve(__dirname, '../wasm/pkg/wasm_api_bg.wasm'))
  await init({ module_or_path: wasmBytes })
})

const rect = (x0: number, y0: number, x1: number, y1: number): Pt2[] => [
  [x0, y0],
  [x1, y0],
  [x1, y1],
  [x0, y1],
]

describe('TextPlaceTool — very small text', () => {
  // An 'i': stem and dot, in em units (canvas Y-down), 1000 units per em.
  it.each([
    ['1 mm', 1e-3],
    ['0.2 mm', 2e-4],
  ])('keeps the dot of an i at %s text height', (_label, height) => {
    const scene = new Scene()
    const onPlaced = vi.fn()
    const onToast = vi.fn()
    const tool = new TextPlaceTool(
      scene,
      new THREE.Group(),
      {
        contours: [
          { points: rect(100, -500, 200, 0), fill: true, glyphIndex: 0 },
          { points: rect(100, -700, 200, -600), fill: true, glyphIndex: 0 },
        ],
        scale: height / 1000,
        depth: height / 5,
        name: '3D Text "i"',
      },
      onPlaced,
      onToast,
    )

    tool.onPointerDown(null, { origin: [0, 0, 1], direction: [0, 0, -1] })

    expect(onToast).not.toHaveBeenCalled()
    expect(onPlaced).toHaveBeenCalledTimes(1)
    const def = scene.instance_def(onPlaced.mock.calls[0][0] as bigint) as bigint
    expect(scene.component_member_objects(def)).toHaveLength(2)
  })
})
