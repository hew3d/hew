/** A straight ground path and a square profile standing at its start. */

import type { Scene } from '../wasm/pkg/wasm_api.js'
import type { Ray } from '../viewport/math'

/** The profile first, the path last: one undo removes the path's segment. */
export function pathAndProfile(scene: Scene, length: number): void {
  const profile = scene.begin_sketch_on_plane(0, 0, 0, 0, 1, 0)
  const c: Array<[number, number]> = [[1.8, 0], [2.2, 0], [2.2, 0.4], [1.8, 0.4]]
  for (let i = 0; i < 4; i++) {
    const a = c[i]
    const b = c[(i + 1) % 4]
    scene.sketch_add_segment(profile, a[0], 0, a[1], b[0], 0, b[1])
  }
  // Drawn as a draw tool draws it, so it is one undo step.
  // oxlint-disable-next-line lingui/no-unlocalized-strings -- an undo step's name in a test
  const path = scene.draft_begin_plane(0, 0, 0, 0, 0, 1, 'Line')
  scene.draft_add_segment(path, 2, 0, 0, 2, length, 0).free()
  scene.draft_end(path)
}

export const pathRay: Ray = { origin: [2, 1.5, 10], direction: [0, 0, -1] }
export const profileRay: Ray = { origin: [2.1, -5, 0.2], direction: [0, 1, 0] }
