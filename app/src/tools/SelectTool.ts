/**
 * SelectTool — the Select tool's pointer/keyboard handling.
 *
 * Selection RESOLUTION (what is under the cursor) is not done here: the click
 * forwards the occlusion-aware inference snap the hover cue already resolved,
 * plus the ray, to `onSelect`, which runs the shared `resolveSelectableRef`
 * (provenance + editing-context scoping + the far-plane depth bound) — the
 * exact same resolver the drag-move arm uses, so click, drag, and hover agree
 * on what is under the cursor by construction. This tool only holds the hover
 * snap (for the status bar), says beside the cursor when the solid under it is
 * locked, and handles Escape.
 */

import { t } from '@lingui/core/macro'
import type { Tool, Snap } from './types'
import type { Ray } from '../viewport/math'
import type { Scene as WasmScene } from '../wasm/loader'
import { lockedLine } from './lockedLine'
import type { NodeRef } from '../panels/treeModel'
import { isDraftRef } from './planeUnits'
import { resolvePickToSelectable } from '../viewport/pickResolve'

/** Select a click: the host resolves the snap+ray into a selectable node
 * (through `resolveSelectableRef`) and updates the selection. `null` snap is a
 * genuine empty click (which may still resolve a solid under the ray). */
export type OnSelect = (snap: Snap | null, ray: Ray) => void

/** The node a click at `snap` and `ray` would select, or null. */
export type ResolveClick = (snap: Snap | null, ray: Ray) => NodeRef | null

export class SelectTool implements Tool {
  readonly name = 'Select'

  /** Live status-bar guidance (see Tool.statusHint). */
  statusHint(): string {
    return t`Click to select — drag an object to move it, drag empty space for a marquee, double-click to enter a group or component.`
  }

  /** Last snap seen on hover (for status display) */
  lastSnap: Snap | null = null

  private onSelect: OnSelect
  private wasmScene: WasmScene
  /** The ray of the last hover; the lock is read under it when asked, so an
   *  undo or a lock change needs no pointer move to show. */
  private hoverRay: Ray | null = null

  private resolveClick: ResolveClick

  constructor(wasmScene: WasmScene, onSelect: OnSelect, resolveClick?: ResolveClick) {
    this.wasmScene = wasmScene
    this.onSelect = onSelect
    this.resolveClick = resolveClick ?? ((_snap, ray) => this.topLevelClick(ray))
  }

  onPointerMove(snap: Snap | null, ray: Ray): void {
    this.lastSnap = snap
    this.hoverRay = ray
  }

  onPointerLeave(): void {
    this.hoverRay = null
  }

  /** A locked solid cannot be dragged or entered; the line beside the cursor
   *  says so first (Tool.hoverHint). Over a drawn line, a region or a guide
   *  the click takes that instead, so there is no line. */
  hoverHint(): string | null {
    const ray = this.hoverRay
    const snap = this.lastSnap
    if (ray === null || snap?.sketch !== undefined || snap?.kind === 'on-guide') return null
    const node = this.resolveClick(snap, ray)
    if (node === null || isDraftRef(node)) return null
    return lockedLine(this.wasmScene, [node], false)
  }

  /** The node a top-level click on the solid under `ray` selects. */
  private topLevelClick(ray: Ray): NodeRef | null {
    const pick = this.wasmScene.pick_face(
      ray.origin[0], ray.origin[1], ray.origin[2],
      ray.direction[0], ray.direction[1], ray.direction[2],
    )
    if (pick === undefined) return null
    try {
      return resolvePickToSelectable(this.wasmScene, pick.object(), [], pick.instance())
    } finally {
      pick.free()
    }
  }

  onPointerDown(snap: Snap | null, ray: Ray): void {
    // Hand the resolved snap and ray to the host, which runs the shared
    // resolver — identical to the drag-move arm's resolution.
    this.onSelect(snap, ray)
  }

  onKey(ev: KeyboardEvent): void {
    if (ev.key === 'Escape') {
      this.cancel()
    }
  }

  cancel(): void {
    this.lastSnap = null
    this.hoverRay = null
  }
}
