/**
 * Audit test (area G): an armed cursor paste across File > New / Open. The
 * viewport tells the active tool through `onDocumentReset`.
 */

import * as THREE from 'three'
import { describe, expect, it, vi } from 'vitest'
import { LibraryPlaceTool } from './LibraryPlaceTool'
import type { Scene as WasmScene } from '../wasm/loader'

describe('an armed cursor paste when another document is loaded', () => {
  it('G18: a click afterwards places nothing in the new document', () => {
    const insert_item = vi.fn(() => ({ rootKinds: [0], rootIds: ['1'] }))
    const tool = new LibraryPlaceTool(
      { insert_item } as unknown as WasmScene,
      new THREE.Group(),
      {
        bytes: Uint8Array.of(1),
        sourceId: null,
        contentHash: null,
        displayName: 'Pasted objects',
        ghost: new THREE.Group(),
        bboxMin: [0, 0, 0],
        bboxMax: [1, 1, 1],
      },
      () => {},
      () => {},
      () => {},
    )
    // What the viewport's notifyLoaded does to the active tool.
    ;(tool as { onDocumentReset?: () => void }).onDocumentReset?.()
    tool.onPointerDown({ x: 1, y: 1, z: 0 } as never, { origin: [1, 1, 5], direction: [0, 0, -1] } as never)
    expect(insert_item).not.toHaveBeenCalled()
  })
})
