/**
 * drawnRegionPick: the drawn sketch region under a ray, with the depth and
 * editing-scope standing that decide whether it or a solid's face behind it
 * takes the click (`regionInFrontOfFace`). Shared by Push/Pull and Offset so
 * the same click means the same thing in both.
 */

import type { Scene as WasmScene } from '../wasm/loader'
import type { Ray } from '../viewport/math'
import { sessionIsOpen, type FaceEligible } from './faceDraw'
import { ctxOfSketch, readPlaneUnits, type PlaneUnitsScene } from './planeUnits'
import { pickRenderMode } from './pickPolicy'

/** A `pick_sketch_region` hit: the region handles plus its ray depth in
 *  metres along the normalized ray (the scale `pick_face` reports in). */
export type RegionPick = {
  sketch: bigint
  region: bigint
  depth: number
  /** The region's sketch is a detached shape (separate-shapes design D8):
   *  drawn to stay apart from the face it lies on. */
  detached: boolean
}

/** The drawn region under `ray`, or null. `pick_sketch_region` only walks
 *  world sketches, so an entered `instance` uses the scoped sibling. */
export function pickDrawnRegion(scene: WasmScene, ray: Ray, instance: bigint | null): RegionPick | null {
  const { origin: o, direction: d } = ray
  const pick = instance !== null
    ? scene.pick_sketch_region_in_instance(instance, o[0], o[1], o[2], d[0], d[1], d[2])
    : scene.pick_sketch_region(o[0], o[1], o[2], d[0], d[1], d[2])
  if (pick === undefined) return null
  try {
    // `pick_sketch_region`'s depth is the ray parameter for the RAW
    // direction; `pick_face`'s is metres along the normalized ray.
    // Bring the world region's onto the same scale so the two compare.
    // The `_in_instance` sibling already answers in world metres (it
    // multiplies its definition-local parameter by the world
    // direction's length itself) — scaling it again would double-count
    // any non-unit direction.
    const dirLen = instance !== null ? 1 : Math.hypot(d[0], d[1], d[2])
    return { sketch: pick.sketch(), region: pick.region(), depth: pick.depth() * dirLen, detached: pick.detached() }
  } finally {
    pick.free()
  }
}

/**
 * Whether the picked region is inside the editing scope, or null when the
 * question does not apply (Wireframe, or nothing is open for editing) or
 * cannot be answered (the region is not in its plane's listing — then the
 * plain depth rule stands). Only a non-Wireframe mode with a scope makes the kernel's
 * picks prefer in-scope candidates, so only there can a region and a face
 * differ in standing. A region picked through the entered instance
 * (`_in_instance`) is in scope by construction; a world region is in scope
 * when it is drawn on an eligible object's face, or is a free sketch of
 * the open session.
 */
export function drawnRegionInScope(
  scene: WasmScene,
  region: RegionPick | null,
  activeInstance: bigint | null,
  isEligible: FaceEligible,
): boolean | null {
  if (region === null || pickRenderMode() === 'wireframe') return null
  if (activeInstance !== null) return true
  try {
    if (!sessionIsOpen(scene)) return null
    const ctx = ctxOfSketch(scene, region.sketch)
    if (ctx === null) return null
    const pu = readPlaneUnits(scene as unknown as PlaneUnitsScene, ctx)
    const hit = pu?.regions.find((r) => r.extrude?.sketch === region.sketch && r.extrude.region === region.region)
    if (hit === undefined) return null
    if (hit.over !== null) return isEligible(hit.over.object, undefined)
    return Array.from(scene.explode_session_sketches() ?? []).includes(region.sketch)
  } catch {
    return null
  }
}
