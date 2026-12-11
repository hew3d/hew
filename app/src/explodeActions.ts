import { t } from '@lingui/core/macro'
import { inHistoryBracket } from './tools/transformSelection'

type BracketScene = Parameters<typeof inHistoryBracket>[0]

/** The kernel calls Explode and Ungroup need. */
type ExplodeScene = BracketScene & {
  ungroup(group: bigint): void
  explode_instance(instance: bigint): BigUint64Array
  instance_ids(): BigUint64Array
  object_ids(): BigUint64Array
}

/** Dissolve every group in one history step. */
export function ungroupGroups(scene: ExplodeScene, groupIds: readonly bigint[]): void {
  inHistoryBracket(scene, t`Ungroup`, () => {
    for (const id of groupIds) scene.ungroup(id)
  })
}

/** Explode every instance in one history step; returns all resulting object ids. */
export function explodeInstances(scene: ExplodeScene, instanceIds: readonly bigint[]): bigint[] {
  return inHistoryBracket(scene, t`Explode`, () => {
    const before = new Set(scene.object_ids())
    const liveAtStart = new Set(scene.instance_ids())
    const objects: bigint[] = []
    for (const id of instanceIds) {
      // Exploding a copy can leave a linked set with one copy; the kernel
      // makes that last copy plain (and hides its placement) in the same
      // call. Such a listed id is already an Object: nothing left to explode.
      // An id that was never live still reaches the kernel and rolls back.
      if (liveAtStart.has(id) && !scene.instance_ids().includes(id)) continue
      objects.push(...scene.explode_instance(id))
    }
    // The last copies the kernel made plain are results too.
    const seen = new Set(objects)
    for (const o of scene.object_ids()) {
      if (!before.has(o) && !seen.has(o)) objects.push(o)
    }
    return objects
  })
}
