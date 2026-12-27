/** 3D Text placed in a view that looks along the ground. */
import * as THREE from 'three'
import { beforeAll, describe, expect, it, vi } from 'vitest'
import { Scene } from '../wasm/pkg/wasm_api.js'
import type { Scene as WasmScene } from '../wasm/loader'
import { TextPlaceTool } from './TextPlaceTool'
import { initKernel } from './endOnRed.kit'

beforeAll(initKernel)

/** A Front parallel view from `y`, looking along +Y. */
function front(y: number): THREE.Camera {
  const camera = new THREE.OrthographicCamera(-5, 5, 5, -5, 0.1, 100)
  camera.position.set(0, y, 0)
  camera.up.set(0, 0, 1)
  camera.lookAt(0, y + 1, 0)
  camera.updateMatrixWorld()
  return camera
}

/** The world bounds of the text a click at (x, z) places. */
function clickAt(camera: THREE.Camera, x: number, z: number): { min: number[]; max: number[] } {
  const scene = new Scene()
  const placed: bigint[] = []
  const toast = vi.fn()
  // One square "glyph", 1 m wide and tall (font y runs down).
  const tool = new TextPlaceTool(
    scene as unknown as WasmScene,
    new THREE.Group(),
    {
      contours: [{ points: [[0, 0], [1, 0], [1, -1], [0, -1]], fill: true, glyphIndex: 0 }],
      scale: 1,
      depth: 0.25,
      name: 'T',
    },
    (id) => placed.push(id),
    toast,
  )
  tool.updateCamera(camera)
  const ray = { origin: [x, camera.position.y, z] as [number, number, number], direction: [0, 1, 0] as [number, number, number] }
  tool.onPointerMove(null, ray)
  tool.onPointerDown(null, ray)
  expect(toast).not.toHaveBeenCalled()
  expect(placed).toHaveLength(1)
  const def = scene.instance_def(placed[0])!
  const pose = scene.instance_pose(placed[0])!
  const [object] = Array.from(scene.component_member_objects(def))
  const b = scene.object_bounds(object, pose)!
  return { min: [b[0], b[1], b[2]], max: [b[3], b[4], b[5]] }
}

describe('3D Text in a Front parallel view', () => {
  it('stands upright where the person clicks, above or below the ground line', () => {
    for (const z of [2, -2]) {
      const { min, max } = clickAt(front(-10), 3, z)
      expect([min[0], max[0]]).toEqual([3, 4])
      expect([min[2], max[2]]).toEqual([z, z + 1])
      // Extruded toward the viewer.
      expect([min[1], max[1]]).toEqual([-0.25, 0])
    }
  })

  it('places with the eye past the drawing origin', () => {
    const { min } = clickAt(front(20), 3, 2)
    expect([min[0], min[2]]).toEqual([3, 2])
    expect(min[1]).toBeGreaterThan(19)
  })
})
