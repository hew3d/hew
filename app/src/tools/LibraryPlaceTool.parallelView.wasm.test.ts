/** A paste or Library placement in a view that looks along the ground. */
import { readFile } from 'node:fs/promises'
import { resolve } from 'node:path'
import * as THREE from 'three'
import { beforeAll, describe, expect, it, vi } from 'vitest'
import init, { Scene } from '../wasm/pkg/wasm_api.js'
import type { Scene as WasmScene } from '../wasm/loader'
import { LibraryPlaceTool } from './LibraryPlaceTool'

beforeAll(async () => {
  await init({ module_or_path: await readFile(resolve(process.cwd(), 'src/wasm/pkg/wasm_api_bg.wasm')) })
})

/** A Front parallel view from `y`, looking along +Y. */
function front(y: number): THREE.Camera {
  const camera = new THREE.OrthographicCamera(-5, 5, 5, -5, 0.1, 100)
  camera.position.set(0, y, 0)
  camera.up.set(0, 0, 1)
  camera.lookAt(0, y + 1, 0)
  camera.updateMatrixWorld()
  return camera
}

/** The affine a click at (x, z) places with. */
function clickAt(camera: THREE.Camera, x: number, z: number, hoverFirst?: [number, number, number]): number[][] {
  const placed: number[][] = []
  const tool = new LibraryPlaceTool(
    new Scene() as unknown as WasmScene,
    new THREE.Group(),
    {
      bytes: new Uint8Array(), sourceId: null, contentHash: null, displayName: 'Pasted objects',
      ghost: new THREE.Group(), bboxMin: [0, 0, 0], bboxMax: [1, 1, 1],
      linkedCommit: (a) => {
        placed.push([a[3], a[7], a[11]])
        return { rootKinds: [], rootIds: [], definitionsReused: 0, worldSketchesSkipped: 0, annotationsSkipped: 0, drawn: [] }
      },
    },
    vi.fn(),
    vi.fn(),
    vi.fn(),
  )
  tool.updateCamera(camera)
  const eyeY = camera.position.y
  if (hoverFirst !== undefined) {
    const [hx, hy, hz] = hoverFirst
    tool.onPointerMove({ x: hx, y: hy, z: hz } as never, { origin: [hx, eyeY, hz], direction: [0, 1, 0] } as never)
  }
  tool.onPointerDown(null, { origin: [x, eyeY, z], direction: [0, 1, 0] } as never)
  return placed
}

describe('placing in a Front parallel view', () => {
  it('places where the person clicks, above or below the ground line', () => {
    expect(clickAt(front(-10), 3, 2)).toEqual([[3, 0, 2]])
    expect(clickAt(front(-10), 3, -2)).toEqual([[3, 0, -2]])
  })

  it('does not place at an earlier snap', () => {
    expect(clickAt(front(-10), 3, 2, [1, 0, 0])).toEqual([[3, 0, 2]])
  })

  it('places with the eye past the drawing origin', () => {
    const [at] = clickAt(front(20), 3, 2)
    expect([at[0], at[2]]).toEqual([3, 2])
    expect(at[1]).toBeGreaterThan(20)
  })
})
