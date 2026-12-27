/**
 * LibraryPlaceTool — cursor placement of a library item (the Library
 * design's insert-and-place flow).
 *
 * Armed by the Library browser (or the command palette's straight-to-cursor
 * insert) with the item's bytes and a pre-built ghost mesh; the ghost then
 * rides the resolved inference snap — endpoints, midpoints, edges, faces,
 * the ground — exactly like Move's rubber-band, with the item's own origin
 * (its saved drawing-axes origin) pinned to the snap point and a small
 * origin crosshair marking it. A single click commits ONE
 * `Scene::insert_item` call: lossless kernel graft, one undo step,
 * provenance-stamped so re-inserting the same item reuses its definition.
 *
 * Unlike TextPlaceTool (which stays armed to stamp repeated text), this
 * tool is one-shot: a library insert duplicates real content, and repeated
 * placement is Move+Alt-copy's job — so a successful placement reports
 * `onPlaced` and the app returns to Select with the new roots selected
 * (the Zoom Window one-shot convention). Esc cancels via `onDone(false)`.
 */

import { t } from '@lingui/core/macro'
import * as THREE from 'three'
import type { Tool, Snap, SnapConstraint } from './types'
import type { Ray } from '../viewport/math'
import type { Scene as WasmScene } from '../wasm/loader'
import type { V3 } from '../viewport/geoHelpers'
import { rayPlaneIntersect } from '../viewport/geoHelpers'
import { groundDrawPlane, inferredAxisPlane, type CameraView } from './drawPlane'
import { getDrawingAxes } from './drawingAxes'
import { cameraView } from './viewPlaneInference'
import { parseKernelErrorCode, kernelErrorMessage } from '../kernelErrors'
import { clearPreview } from './transformPreview'

/** What one committed insert created — the app selects these roots. */
export interface LibraryInsertResult {
  /** Parallel arrays: kind 0 = object, 1 = group, 2 = instance. */
  rootKinds: number[]
  rootIds: bigint[]
  definitionsReused: number
  worldSketchesSkipped: number
  annotationsSkipped: number
  /** A clipboard paste's drawing, one entry per pasted sketch (empty for a
   *  Library insert): where `pastedDrawingRefs` finds the pasted shapes. */
  drawn: DrawnInsert[]
}

/** One sketch a paste drew (`insert_item`'s `drawn`, world coordinates). */
export interface DrawnInsert {
  /** `[px,py,pz,nx,ny,nz]`: the plane it was drawn on. */
  plane: number[]
  /** The new detached sketch, for a detached shape. */
  detached: bigint | null
  /** Every pasted segment. */
  anchors: [V3, V3][]
}

/** Everything the browser hands the tool. The ghost group's ownership
 *  transfers to the tool (disposed via `clearPreview` on cancel/commit). */
export interface LibraryPlacement {
  bytes: Uint8Array
  /** `hew.library` provenance; both or neither. */
  sourceId: string | null
  contentHash: string | null
  /** The clipboard origin (the app's per-window nonce) of a PASTE — the
   *  same nonce `extract_item` was given at Copy — so the kernel links a
   *  pasted component instance to the definition it was copied from when
   *  the paste lands in the same document. Library placements leave it
   *  unset: a library item has no original to link to. */
  origin?: string | null
  /**
   * How the item's coordinates are turned against the document's: a
   * row-major 3×4 affine of which only the linear part is read. A clipboard
   * copy taken while the drawing axes were turned is expressed in those
   * axes, and a paste must keep the orientation the content had. Unset for
   * a Library item: its saved axes ARE how it means to be placed.
   */
  orientation?: readonly number[] | null
  displayName: string
  /** Ghost meshes in ITEM coordinates (origin = the item's own origin). */
  ghost: THREE.Group
  /** Item-space bounds (origin-marker scale + status). */
  bboxMin: V3
  bboxMax: V3
  /**
   * A linked paste: given the item→world affine the click resolved, place
   * linked copies and report them (the tool then skips `insert_item`).
   * Returns `null` when the copy cannot link, and the tool places an
   * independent copy as usual; a string does the same and is said once the
   * copy is placed. Throws like the kernel on a refusal.
   */
  linkedCommit?: (affine: Float64Array) => LibraryInsertResult | string | null
}

export type OnPlaced = (result: LibraryInsertResult) => void
/** Fired exactly once when the tool retires. `placed` is true after a
 *  successful placement (after `onPlaced`). `byUser` distinguishes an
 *  explicit finish (a commit, or the user's own Esc) — where the caller
 *  should restore the Select tool — from a ToolController takeover (another
 *  tool is already replacing this one; restoring Select there would
 *  clobber the incoming tool: `ToolController.setTool` cancels the
 *  outgoing tool BEFORE installing the new one). */
export type OnDone = (placed: boolean, byUser: boolean) => void
export type OnToast = (message: string, code?: string) => void

const GHOST_ORIGIN_COLOR = 0xf5d76a

export class LibraryPlaceTool implements Tool {
  readonly name = 'LibraryPlace'

  private wasmScene: WasmScene
  private preview: THREE.Group
  private placement: LibraryPlacement
  private onPlaced: OnPlaced
  private onDone: OnDone
  private onToast: OnToast

  private ghostRoot: THREE.Group | null = null
  private finished = false
  /** The camera (forward and eye) from `updateCamera`: over empty space the
   *  item goes on the axis plane that faces the camera. */
  private view: CameraView | null = null

  constructor(
    wasmScene: WasmScene,
    previewGroup: THREE.Group,
    placement: LibraryPlacement,
    onPlaced: OnPlaced,
    onDone: OnDone,
    onToast: OnToast,
  ) {
    this.wasmScene = wasmScene
    this.preview = previewGroup
    this.placement = placement
    this.onPlaced = onPlaced
    this.onDone = onDone
    this.onToast = onToast
  }

  statusHint(): string {
    const name = this.placement.displayName
    return t`Click to place "${name}" — full inference snapping, exactly like Move. Esc cancels.`
  }

  /** An armed placement is a live gesture: Escape must cancel IT — not pop
   *  an open edit context or close a session frame underneath it — until
   *  it commits or is cancelled (the Viewport Escape ladder's
   *  `toolHasArmedGesture` contract; adversarial review S14, matching the
   *  pill's own "Esc cancel" promise). */
  hasArmedGesture(): boolean {
    return !this.finished
  }

  /** Lazily mount the ghost (item mesh + origin crosshair) into the shared
   *  preview group the first time the cursor resolves a point. */
  private _ensureGhost(): THREE.Group {
    if (this.ghostRoot !== null) return this.ghostRoot
    const root = new THREE.Group()
    const affine = this._affineAt([0, 0, 0])
    this.placement.ghost.applyMatrix4(new THREE.Matrix4().set(
      affine[0], affine[1], affine[2], affine[3],
      affine[4], affine[5], affine[6], affine[7],
      affine[8], affine[9], affine[10], affine[11],
      0, 0, 0, 1,
    ))
    root.add(this.placement.ghost)
    root.add(this._originMarker())
    this.preview.add(root)
    this.ghostRoot = root
    return root
  }

  /** Small crosshair at the item origin — the design's yellow origin cue
   *  ("insertion point = the item's saved axes origin"). World-sized from
   *  the item's own bounds so it reads at any item scale. */
  private _originMarker(): THREE.Object3D {
    const [ax, ay, az] = this.placement.bboxMin
    const [bx, by, bz] = this.placement.bboxMax
    const diag = Math.hypot(bx - ax, by - ay, bz - az)
    const r = Math.min(Math.max(diag * 0.06, 0.015), 0.5)
    const pts = [
      -r, 0, 0, r, 0, 0,
      0, -r, 0, 0, r, 0,
      0, 0, -r, 0, 0, r,
    ]
    const geom = new THREE.BufferGeometry()
    geom.setAttribute('position', new THREE.Float32BufferAttribute(pts, 3))
    const mat = new THREE.LineBasicMaterial({
      color: GHOST_ORIGIN_COLOR,
      transparent: true,
      opacity: 0.95,
      depthTest: false,
    })
    const lines = new THREE.LineSegments(geom, mat)
    lines.renderOrder = 3
    return lines
  }

  /** The item→world affine that puts the item's origin at `point`, in the
   *  item's `orientation`. */
  private _affineAt(point: V3): Float64Array {
    const m = this.placement.orientation ?? [1, 0, 0, 0, 0, 1, 0, 0, 0, 0, 1, 0]
    return new Float64Array([
      m[0], m[1], m[2], point[0],
      m[4], m[5], m[6], point[1],
      m[8], m[9], m[10], point[2],
    ])
  }

  updateCamera(camera: THREE.Camera): void {
    this.view = cameraView(camera)
  }

  /** A miss over empty space lands on the axis plane the view faces, as the
   *  draw tools do (`fallbackPlane` only, so any geometry still snaps). */
  snapConstraint(): SnapConstraint | null {
    if (this.view === null) return null
    const inferred = inferredAxisPlane(getDrawingAxes(this.wasmScene), this.view)
    if (inferred.ground) return null
    return { fallbackPlane: { point: inferred.origin, normal: inferred.normal } }
  }

  /** The placement point under the cursor: the inference snap when one is
   *  live (Move parity), else the hit on the plane the view faces. A view
   *  along that plane (a Front view of the ground) takes the plane through
   *  the drawing origin that looks straight back at the camera. `null` only
   *  with no camera and no ground under the cursor. */
  private _resolvePoint(snap: Snap | null, ray: Ray): V3 | null {
    if (snap !== null) return [snap.x, snap.y, snap.z]
    const axes = this.view === null ? null : getDrawingAxes(this.wasmScene)
    const plane = axes === null ? groundDrawPlane() : inferredAxisPlane(axes, this.view!)
    const hit = rayPlaneIntersect(ray.origin, ray.direction, plane.origin, plane.normal)
    if (hit !== null || axes === null) return hit
    const { dir, eye } = this.view!
    const ahead = rayPlaneIntersect(ray.origin, ray.direction, axes.origin, dir)
    if (ahead !== null) return ahead
    // The origin is behind the eye: the same plane, as far ahead of the eye
    // as the origin is from it.
    const far = Math.max(Math.hypot(...eye.map((v, i) => v - axes.origin[i])), 1)
    const through: V3 = [eye[0] + dir[0] * far, eye[1] + dir[1] * far, eye[2] + dir[2] * far]
    return rayPlaneIntersect(ray.origin, ray.direction, through, dir)
  }

  onPointerMove(snap: Snap | null, ray: Ray): void {
    // A ray that resolves nothing leaves the ghost where it was.
    const point = this._resolvePoint(snap, ray)
    if (point === null) return
    const root = this._ensureGhost()
    root.position.set(point[0], point[1], point[2])
  }

  onPointerDown(snap: Snap | null, ray: Ray): void {
    if (this.finished) return
    const point = this._resolvePoint(snap, ray)
    if (point === null) return
    const affine = this._affineAt(point)
    let result: LibraryInsertResult
    let notice: string | null = null
    try {
      const linked = this.placement.linkedCommit?.(affine) ?? null
      if (typeof linked === 'string') notice = linked
      if (linked !== null && typeof linked !== 'string') {
        result = linked
      } else {
        result = parseInsertResult(
          this.wasmScene.insert_item(
            this.placement.bytes,
            affine,
            this.placement.sourceId ?? undefined,
            this.placement.contentHash ?? undefined,
            this.placement.origin ?? undefined,
          ),
        )
      }
    } catch (err) {
      // A refusal (open component session, unloadable item) leaves the
      // document untouched; report it and stay armed so the user can Esc
      // or try another spot deliberately.
      const code = parseKernelErrorCode(err)
      const rawMsg = err instanceof Error ? err.message : String(err)
      this.onToast(kernelErrorMessage(code ?? 'Unknown', rawMsg), code ?? undefined)
      return
    }
    this._teardown()
    this.finished = true
    this.onPlaced(result)
    if (notice !== null) this.onToast(notice)
    this.onDone(true, true)
  }

  onKey(ev: KeyboardEvent): void {
    if (ev.key === 'Escape') {
      this.escPressed = true
      this.cancel()
    }
  }

  /** Another document was loaded: what was armed belongs to the previous
   *  one. Cancels as Escape does, so the app returns to Select. */
  onDocumentReset(): void {
    this.escPressed = true
    this.cancel()
  }

  private escPressed = false

  /** Also invoked by the ToolController when another tool takes over —
   *  `finished` keeps the post-placement `setTool(Select)` switch from
   *  double-reporting, and `escPressed` tells a user Esc from a takeover
   *  (see [`OnDone`]). */
  cancel(): void {
    this._teardown()
    if (this.finished) return
    this.finished = true
    this.onDone(false, this.escPressed)
  }

  private _teardown(): void {
    if (this.ghostRoot !== null) {
      clearPreview(this.preview)
      this.ghostRoot = null
    }
  }
}

/** Parse `Scene::insert_item`'s plain-JS report (root ids cross as decimal
 *  strings — the harness convention). Exported for tests. */
export function parseInsertResult(raw: unknown): LibraryInsertResult {
  const obj = (raw ?? {}) as Record<string, unknown>
  const kinds = Array.isArray(obj.rootKinds) ? (obj.rootKinds as unknown[]) : []
  const ids = Array.isArray(obj.rootIds) ? (obj.rootIds as unknown[]) : []
  const num = (v: unknown): number => (typeof v === 'number' && Number.isFinite(v) ? v : 0)
  return {
    rootKinds: kinds.map((k) => num(k)),
    rootIds: ids.map((v) => BigInt(typeof v === 'string' ? v : 0)),
    definitionsReused: num(obj.definitionsReused),
    worldSketchesSkipped: num(obj.worldSketchesSkipped),
    annotationsSkipped: num(obj.annotationsSkipped),
    drawn: parseDrawn(obj.drawn),
  }
}

/** `insert_item`'s `drawn` entries, parsed. Exported for tests. */
export function parseDrawn(raw: unknown): DrawnInsert[] {
  if (!Array.isArray(raw)) return []
  const out: DrawnInsert[] = []
  for (const d of raw as unknown[]) {
    const o = (d ?? {}) as Record<string, unknown>
    const plane = Array.isArray(o.plane) ? (o.plane as unknown[]).map((x) => (typeof x === 'number' ? x : 0)) : []
    if (plane.length !== 6) continue
    const detached = typeof o.detached === 'string' ? BigInt(o.detached) : null
    const anchors: [V3, V3][] = []
    for (const seg of Array.isArray(o.anchors) ? (o.anchors as unknown[]) : []) {
      if (!Array.isArray(seg) || seg.length !== 2) continue
      const [a, b] = seg as unknown[]
      if (!Array.isArray(a) || !Array.isArray(b) || a.length !== 3 || b.length !== 3) continue
      anchors.push([a as V3, b as V3])
    }
    out.push({ plane, detached, anchors })
  }
  return out
}
