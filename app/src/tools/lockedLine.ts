/**
 * The "Locked" line beside the cursor for Move, Rotate, Scale and Flip: the
 * same words the click's toast would say (lock/lockGate.ts), shown before the
 * click when it would do nothing at all.
 */

import { gateCopyOperands, leaveBehind } from '../lock/lockGate'
import { splitLocked, type LockScene } from '../lock/lockModel'
import type { NodeRef } from '../panels/treeModel'

/**
 * The line for a click that would act on `nodes`, or null when it would go
 * ahead. `copy` is a mirrored or moved copy, which a node's own lock allows.
 */
export function lockedLine(scene: LockScene, nodes: readonly NodeRef[], copy: boolean): string | null {
  if (nodes.length === 0) return null
  let line: string | null = null
  const say = (message: string): void => { line = message }
  if (copy) return gateCopyOperands(scene, nodes, say) === null ? line : null
  // Something that runs stops the walk at once: this is read on every
  // pointer move.
  if (nodes.some((n) => splitLocked(scene, [n], { descendants: true }).go.length > 0)) return null
  return leaveBehind(scene, nodes, say, { descendants: true }) === null ? line : null
}
