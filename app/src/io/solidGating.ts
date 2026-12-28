/**
 * Solid gating — the product point of the STL/3MF export dialogs: warn
 * before writing a file containing any non-watertight object. Query-only;
 * never repairs.
 *
 * Split out of the retired `stlExport.ts` (the exporters themselves moved
 * to `crates/mesh-export`; this piece has no Rust equivalent because it is
 * pure UI policy — a pre-export confirmation, not part of any file format)
 * so `App.tsx`'s warning dialog keeps a home once that file is gone.
 */

/**
 * The minimal slice of the wasm `Scene` surface the gating query needs —
 * structural, so tests can pass a plain mock.
 */
export interface SolidQueryScene {
  object_ids(): BigUint64Array
  instance_ids(): BigUint64Array
  /** The EXPANDED leaf-object placements of an instance's definition —
   * nested member instances composed, member groups descended (the same
   * expansion the renderer draws and `crates/mesh-export`'s writers walk).
   * For a flat definition this is exactly `component_member_objects`. */
  instance_expanded_members(instance: bigint): BigUint64Array
  object_solid(id: bigint): boolean
  object_name(object: bigint): string | undefined
  /** Hidden by the node itself, a group above it or a hidden tag.
   * `kind`: 0 = object, 2 = instance. */
  node_effectively_hidden?(kind: number, id: bigint): boolean
  /** 1 or 0 per `instance_expanded_members` entry: whether it is shown
   * inside its definition. */
  instance_expanded_shown?(instance: bigint): Uint8Array
}

/** One non-watertight object that would be included in the export. */
export interface NonSolidObject {
  id: bigint
  name: string
}

/**
 * Every object an STL/3MF export would include that is NOT a watertight
 * solid: the shown top-level objects plus each shown instance's shown
 * definition members (the same set `crates/mesh-export`'s writers walk;
 * hidden things are not exported), deduplicated.
 * The export itself includes these objects regardless of this
 * check's result — this only powers the warning dialog naming them first.
 */
export function collectNonSolidObjects(scene: SolidQueryScene): NonSolidObject[] {
  const seen = new Set<bigint>()
  const out: NonSolidObject[] = []

  const check = (id: bigint) => {
    if (seen.has(id)) return
    seen.add(id)
    if (scene.object_solid(id)) return
    out.push({ id, name: scene.object_name(id) ?? `Object ${id}` })
  }

  for (const id of scene.object_ids()) {
    if (scene.node_effectively_hidden?.(0, id) !== true) check(id)
  }
  for (const instanceId of scene.instance_ids()) {
    if (scene.node_effectively_hidden?.(2, instanceId) === true) continue
    const shown = scene.instance_expanded_shown?.(instanceId)
    scene.instance_expanded_members(instanceId).forEach((memberId, i) => {
      if (shown?.[i] !== 0) check(memberId)
    })
  }

  return out
}
