/**
 * View ▸ Hide Rest of Model: while a context is open, everything outside it
 * is hidden instead of dimmed. The rest is derived, never stored: it is
 * merged into what the renderer and the kernel hide (`effectiveHidden`) and
 * stays out of the base hidden sets that saves, Scenes and prints read.
 */

/** World object and instance ids. */
export interface HiddenIds {
  objects: readonly bigint[]
  instances: readonly bigint[]
}

export const NO_REST: HiddenIds = { objects: [], instances: [] }

export interface HideRestInput {
  /** The renderer's lit sets: `null` restricts nothing of that kind, and both
   *  `null` means no context is open. */
  lit: { objects: ReadonlySet<bigint> | null; instances: ReadonlySet<bigint> | null }
  objectIds: () => Iterable<bigint>
  instanceIds: () => Iterable<bigint>
  /** Never hidden: selected leaves and explicit isolation targets. */
  shown: () => { objects: ReadonlySet<bigint>; instances: ReadonlySet<bigint> }
}

/** Exactly what the renderer dims, less what must stay in sight. Reads
 *  nothing from the kernel when no context is open. */
export function resolveHideRest({ lit, objectIds, instanceIds, shown }: HideRestInput): HiddenIds {
  if (lit.objects === null && lit.instances === null) return NO_REST
  const keep = shown()
  const objects: bigint[] = []
  if (lit.objects !== null) {
    for (const id of objectIds()) if (!lit.objects.has(id) && !keep.objects.has(id)) objects.push(id)
  }
  const instances: bigint[] = []
  for (const id of instanceIds()) {
    if (!(lit.instances?.has(id) ?? false) && !keep.instances.has(id)) instances.push(id)
  }
  return { objects, instances }
}

export function isEmptyRest(rest: HiddenIds): boolean {
  return rest.objects.length === 0 && rest.instances.length === 0
}

/** Same ids in the same (kernel) order. */
export function sameRest(a: HiddenIds, b: HiddenIds): boolean {
  const same = (x: readonly bigint[], y: readonly bigint[]): boolean =>
    x.length === y.length && x.every((id, i) => id === y[i])
  return same(a.objects, b.objects) && same(a.instances, b.instances)
}
