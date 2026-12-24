/** `LibraryPlacement.orientation`: the ghost and the insert turn alike. */

import * as THREE from 'three'
import { describe, expect, it, vi } from 'vitest'
import { LibraryPlaceTool, type LibraryPlacement } from './LibraryPlaceTool'
import type { Scene as WasmScene } from '../wasm/loader'

const snap = { x: 3, y: 4, z: 5 } as never
const ray = { origin: [3, 4, 9], direction: [0, 0, -1] } as never

function arm(orientation?: number[] | null) {
  const insert_item = vi.fn((_bytes: Uint8Array, _affine: Float64Array) => ({ rootKinds: [0], rootIds: ['1'] }))
  const ghost = new THREE.Group()
  const point = new THREE.Object3D()
  point.position.set(1, 0, 0)
  ghost.add(point)
  const placement: LibraryPlacement = {
    bytes: Uint8Array.of(1), sourceId: null, contentHash: null, orientation,
    displayName: 'x', ghost, bboxMin: [0, 0, 0], bboxMax: [1, 1, 1],
  }
  const onDone = vi.fn()
  const preview = new THREE.Group()
  const tool = new LibraryPlaceTool({ insert_item } as unknown as WasmScene, preview, placement, () => {}, onDone, () => {})
  return { tool, insert_item, point, onDone, preview }
}

describe('LibraryPlaceTool orientation', () => {
  it('turns the ghost and the insert, and takes the place from the cursor', () => {
    // A quarter turn about Z, copied from somewhere else.
    const { tool, insert_item, point, preview } = arm([0, -1, 0, 50, 1, 0, 0, 60, 0, 0, 1, 70])
    tool.onPointerMove(snap, ray)
    preview.updateMatrixWorld(true)
    const shown = point.getWorldPosition(new THREE.Vector3())
    expect(shown.x).toBeCloseTo(3)
    expect(shown.y).toBeCloseTo(5)
    expect(shown.z).toBeCloseTo(5)
    tool.onPointerDown(snap, ray)
    expect(Array.from(insert_item.mock.calls[0][1])).toEqual([0, -1, 0, 3, 1, 0, 0, 4, 0, 0, 1, 5])
  })

  it('leaves a Library item, which has none, unturned', () => {
    const { tool, insert_item } = arm()
    tool.onPointerDown(snap, ray)
    expect(Array.from(insert_item.mock.calls[0][1])).toEqual([1, 0, 0, 3, 0, 1, 0, 4, 0, 0, 1, 5])
  })

  it('retires as Escape does when another document is loaded', () => {
    const { tool, onDone } = arm()
    tool.onDocumentReset()
    expect(onDone).toHaveBeenCalledExactlyOnceWith(false, true)
    expect(tool.hasArmedGesture()).toBe(false)
  })
})
