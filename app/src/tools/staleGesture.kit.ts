/**
 * Real-kernel setup for a gesture that is still armed when the document
 * changes under it: undo/redo (driven as the Viewport's runUndo does) and a
 * document load (driven as its notifyLoaded does).
 */

import type { Scene } from '../wasm/pkg/wasm_api.js'
import type { Ray } from '../viewport/math'
import type { Snap } from './types'

/** A [0,1]x[0,1] box on the ground, `height` tall. The extrude is the last
 *  history step. */
export function makeBox(scene: Scene, height = 1): bigint {
  const sketch = scene.begin_sketch_on_plane(0, 0, 0, 0, 0, 1)
  const c: Array<[number, number]> = [[0, 0], [1, 0], [1, 1], [0, 1]]
  for (let i = 0; i < 4; i++) {
    const a = c[i]
    const b = c[(i + 1) % 4]
    scene.sketch_add_segment(sketch, a[0], a[1], 0, b[0], b[1], 0)
  }
  return scene.extrude_region(sketch, scene.sketch_regions(sketch)[0], height)
}

/** A ray from straight above (x, y) looking down. */
export const down = (x: number, y: number): Ray => ({ origin: [x, y, 10], direction: [0, 0, -1] })
export const on = (x: number, y: number, z: number, kind: Snap['kind'] = 'face'): Snap => ({ x, y, z, kind })

interface Tool {
  onPointerMove(snap: Snap | null, ray: Ray): void
  onPointerDown(snap: Snap | null, ray: Ray): void
}

/** Hover then click the point (x, y, z) from above. */
export function click(tool: Tool, x: number, y: number, z = 1): void {
  tool.onPointerMove(on(x, y, z), down(x, y))
  tool.onPointerDown(on(x, y, z), down(x, y))
}

/** Undo as the Viewport's runUndo does it. */
export function undo(scene: Scene, tool: object): void {
  scene.scene_undo().free()
  ;(tool as { onHistoryChanged?: () => void }).onHistoryChanged?.()
}

/** Open another document as the Viewport's notifyLoaded sees it. */
export function load(scene: Scene, bytes: Uint8Array, tool: object): void {
  scene.load(bytes)
  ;(tool as { onDocumentReset?: () => void }).onDocumentReset?.()
}
