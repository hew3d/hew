/** The ghost of a linked paste whose sources have moved since Copy: one part
 *  per source (`linkedGhostParts`), each put back where it was copied from. */

import * as THREE from 'three'
import { buildItemGhost, type ItemGhost } from '../library/ghostBuilder'

export async function buildLinkedGhost(parts: { bytes: Uint8Array; move: number[] | null }[]): Promise<ItemGhost> {
  const group = new THREE.Group()
  const bounds = new THREE.Box3()
  for (const part of parts) {
    const built = await buildItemGhost(part.bytes)
    const m = part.move ?? [1, 0, 0, 0, 0, 1, 0, 0, 0, 0, 1, 0]
    const matrix = new THREE.Matrix4().set(
      m[0], m[1], m[2], m[3],
      m[4], m[5], m[6], m[7],
      m[8], m[9], m[10], m[11],
      0, 0, 0, 1,
    )
    built.group.applyMatrix4(matrix)
    group.add(built.group)
    bounds.union(new THREE.Box3(new THREE.Vector3(...built.bboxMin), new THREE.Vector3(...built.bboxMax)).applyMatrix4(matrix))
  }
  return { group, bboxMin: bounds.min.toArray(), bboxMax: bounds.max.toArray() }
}
