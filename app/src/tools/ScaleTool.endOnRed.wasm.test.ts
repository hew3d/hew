/**
 * S37 oracle: the END-ON lock red state for the Scale tool (real kernel, real
 * SnapService, real camera). Surface `Scale:blocked`.
 *
 * A face grip carries an axis lock by itself (`snapConstraint`: anchor = the
 * grabbed grip, lockAxis = the driven axis). Seen end-on (the +Z grip in a
 * Top view, +Y in a Front view, +X in a Right view) the pointer cannot set
 * the factor: over empty space the kernel answers the grip itself, the
 * factor is exactly 1 and a click is a silent identity no-op that closes the
 * gesture (driven: undo depth unchanged, no toast). The approved replacement
 * is the red state Line and Move have: the blocked state before the click
 * (reason in the status bar and cursor hint, blocked color), a click that
 * does nothing (no change, no history, no toast, the drag stays open), a
 * typed factor that still scales, and a hovered reference that scales to its
 * station and is not red.
 *
 * Scale-specific facts the oracle encodes:
 *  - the state exists only while a face grip is dragged; corner and edge
 *    grips have no lock (no state, behavior unchanged),
 *  - it is judged from the same predicate as Line/Move (snap is the no-winner
 *    fallback, equal to the grab point, the ray not over the grip), so no
 *    wasm-api change.
 *
 * GUARD cases pass on the unfixed code. Assumed API: see endOnScaleTape.kit.ts.
 */

import { beforeAll, describe, expect, it } from 'vitest'
import * as THREE from 'three'
import { ScaleTool } from './ScaleTool'
import { cueColors } from './FollowMeTool'
import type { NodeRef } from '../panels/treeModel'
import type { Ray } from '../viewport/math'
import {
  END_ON_REASON, hasColor, initKernel, key, makeBox, makeCamera, makeRig,
  type CamKind, type Rig, type V3,
} from './endOnScaleTape.kit'

beforeAll(initKernel)

interface ScaleView {
  name: string
  kind: CamKind
  camera: () => THREE.Camera
  /** The face grip that points at the camera, its axis, and its station. */
  grip: V3
  axis: 0 | 1 | 2
  /** Empty space for the hover (nothing within a pointer's reach of anything). */
  empty: V3
  /** An endpoint of the reference box (x 2..3, y 1..2, z 0..1) at a station along `axis` and what it scales to. */
  refPoint: V3
  refStation: number
  /** A face grip whose axis lies in the screen plane and a cursor over empty space on its line. */
  sideGrip: V3
  sideAxis: 0 | 1 | 2
  sideCursor: V3
}

// Box A: x 0..1, y 0..1, z 0..0.5. Pivot is the opposite face (station 0).
const VIEWS: ScaleView[] = [
  { name: 'Top view, +Z grip (blue)', kind: 'parallel', camera: () => makeCamera('parallel', [0, 0, 50], [0, 1, 0]), grip: [0.5, 0.5, 0.5], axis: 2, empty: [2.5, 2, 0.5], refPoint: [2, 1, 1], refStation: 1, sideGrip: [1, 0.5, 0.25], sideAxis: 0, sideCursor: [2.5, 0.5, 0.25] },
  { name: 'Front view (down -Y), +Y grip (green)', kind: 'parallel', camera: () => makeCamera('parallel', [0, 50, 0], [0, 0, 1]), grip: [0.5, 1, 0.25], axis: 1, empty: [2.5, 1, 1.75], refPoint: [2, 2, 1], refStation: 2, sideGrip: [1, 0.5, 0.25], sideAxis: 0, sideCursor: [2.5, 0.5, 0.25] },
  { name: 'Right view (down -X), +X grip (red)', kind: 'parallel', camera: () => makeCamera('parallel', [50, 0, 0], [0, 0, 1]), grip: [1, 0.5, 0.25], axis: 0, empty: [1, 2.5, 1.75], refPoint: [3, 1, 1], refStation: 3, sideGrip: [0.5, 1, 0.25], sideAxis: 1, sideCursor: [0.5, 2.5, 0.25] },
]

const WPP = (): number => 0.01 // parallel worldPerPixel (the rig's)

interface Run {
  rig: Rig
  tool: ScaleTool
  commits: ReturnType<typeof makeCommits>
  box: bigint
  hover: (w: V3) => void
  down: (w: V3) => void
  bounds: () => number[]
}

function makeCommits(): { n: number } {
  return { n: 0 }
}

/** An oblique ray through `target` (the +Z and -Z grips share a pixel in an end-on view, so the grab click is aimed from the side, as ScaleTool.test.ts does). */
function obliqueRay(target: V3): Ray {
  const off: V3 = [5.3, 7.1, 11.7]
  const len = Math.hypot(...off)
  return {
    origin: [target[0] + off[0], target[1] + off[1], target[2] + off[2]],
    direction: [-off[0] / len, -off[1] / len, -off[2] / len],
  }
}

function start(kind: CamKind, camera: () => THREE.Camera, grabAt: V3, opts: { ref?: boolean } = {}): Run {
  const rig = makeRig(kind, camera())
  const box = makeBox(rig.scene, 0, 0, 1, 1, 0.5)
  if (opts.ref) makeBox(rig.scene, 2, 1, 3, 2, 1)
  // Scale reads the selection's box from the rendered mesh named Object_<id>.
  const objectsGroup = new THREE.Group()
  const bounds = (): number[] => Array.from(rig.scene.object_bounds(box))
  const b = bounds()
  const mesh = new THREE.Mesh(new THREE.BoxGeometry(b[3] - b[0], b[4] - b[1], b[5] - b[2]))
  mesh.name = `Object_${box}`
  mesh.position.set((b[0] + b[3]) / 2, (b[1] + b[4]) / 2, (b[2] + b[5]) / 2)
  mesh.updateMatrixWorld(true)
  objectsGroup.add(mesh)
  const commits = makeCommits()
  const selection: NodeRef[] = [{ kind: 'object', id: box }]
  const tool = new ScaleTool(
    rig.scene as never, rig.preview, objectsGroup, selection, () => { commits.n += 1 }, (m: string) => rig.toasts.push(m),
  )
  tool.activate()
  tool.updateGripScale(rig.cam, WPP)
  const hover = (w: V3): void => {
    const { snap, ray } = rig.resolveAt(tool, w)
    tool.onPointerMove(snap, ray)
  }
  const down = (w: V3): void => {
    const { snap, ray } = rig.resolveAt(tool, w)
    tool.onPointerDown(snap, ray)
  }
  tool.onPointerMove(null, obliqueRay(grabAt))
  tool.onPointerDown(null, obliqueRay(grabAt))
  return { rig, tool, commits, box, hover, down, bounds }
}

const reasonOf = (tool: ScaleTool): string | null =>
  (tool as unknown as { blockedReason?: () => string | null }).blockedReason?.() ?? null

describe.each(VIEWS)('Scale, end-on face grip: $name', (view) => {
  it('sanity: the grip click starts the drag', () => {
    const r = start(view.kind, view.camera, view.grip)
    expect(r.tool.capturingInput()).toBe(true)
    const b0 = r.bounds()
    expect(b0[3 + view.axis]).toBeCloseTo(view.grip[view.axis], 9)
    r.rig.free()
  })

  it('empty space: the blocked state is set (reason, status hint, cursor hint, blocked color)', () => {
    const r = start(view.kind, view.camera, view.grip)
    r.hover(view.empty)
    r.hover(view.empty)
    expect(reasonOf(r.tool)).toBe(END_ON_REASON)
    expect(r.tool.statusHint()).toContain(END_ON_REASON)
    expect(r.tool.hoverHint?.() ?? '').toContain(END_ON_REASON)
    expect(hasColor(r.rig.preview, cueColors().blocked)).toBe(true)
    r.rig.free()
  })

  it('empty space: the click does nothing - no change, no history entry, no toast, the drag stays open (no silent close)', () => {
    const r = start(view.kind, view.camera, view.grip)
    r.hover(view.empty)
    r.hover(view.empty)
    const depth = r.rig.scene.undo_depth()
    const hash = r.rig.scene.state_hash()
    const b0 = r.bounds()
    r.down(view.empty)
    expect(r.rig.toasts).toEqual([])
    expect(r.rig.scene.undo_depth()).toBe(depth)
    expect(r.rig.scene.state_hash()).toBe(hash)
    expect(r.bounds()).toEqual(b0)
    expect(r.tool.capturingInput()).toBe(true) // today: false (the identity click closed the gesture)
    expect(reasonOf(r.tool)).toBe(END_ON_REASON)
    r.rig.free()
  })

  it('GUARD empty space: a typed factor still scales (2 doubles the extent along the axis)', () => {
    const r = start(view.kind, view.camera, view.grip)
    r.hover(view.empty)
    r.hover(view.empty)
    const depth = r.rig.scene.undo_depth()
    const b0 = r.bounds()
    key(r.tool, '2')
    key(r.tool, 'Enter')
    expect(r.rig.toasts).toEqual([])
    expect(r.rig.scene.undo_depth()).toBe(depth + 1)
    const b = r.bounds()
    expect(b[3 + view.axis]).toBeCloseTo(2 * view.grip[view.axis], 6)
    for (const i of [0, 1, 2].filter((i) => i !== view.axis)) {
      expect(b[i]).toBeCloseTo(b0[i], 9)
      expect(b[3 + i]).toBeCloseTo(b0[3 + i], 9)
    }
    r.rig.free()
  })

  it('GUARD reference hover: NOT blocked, and the click scales to the reference station', () => {
    const r = start(view.kind, view.camera, view.grip, { ref: true })
    r.hover(view.refPoint)
    r.hover(view.refPoint)
    expect(reasonOf(r.tool)).toBeNull()
    expect(r.tool.statusHint()).not.toContain(END_ON_REASON)
    expect(r.tool.hoverHint?.() ?? '').not.toContain(END_ON_REASON)
    expect(hasColor(r.rig.preview, cueColors().blocked)).toBe(false)
    const depth = r.rig.scene.undo_depth()
    r.down(view.refPoint)
    expect(r.rig.toasts).toEqual([])
    expect(r.rig.scene.undo_depth()).toBe(depth + 1)
    expect(r.bounds()[3 + view.axis]).toBeCloseTo(view.refStation, 6)
    r.rig.free()
  })
})

describe('Scale, outside the end-on state', () => {
  it.each(VIEWS)('GUARD a face grip in the screen plane ($name): NOT blocked, the click scales to the cursor', (view) => {
    const r = start(view.kind, view.camera, view.sideGrip)
    r.hover(view.sideCursor)
    r.hover(view.sideCursor)
    expect(reasonOf(r.tool)).toBeNull()
    expect(r.tool.statusHint()).not.toContain(END_ON_REASON)
    expect(hasColor(r.rig.preview, cueColors().blocked)).toBe(false)
    const depth = r.rig.scene.undo_depth()
    r.down(view.sideCursor)
    expect(r.rig.toasts).toEqual([])
    expect(r.rig.scene.undo_depth()).toBe(depth + 1)
    expect(r.bounds()[3 + view.sideAxis]).toBeCloseTo(view.sideCursor[view.sideAxis], 1)
    r.rig.free()
  })

  it('GUARD a corner grip (no lock) in a Top view: NOT blocked, the click scales', () => {
    const v = VIEWS[0]
    const r = start(v.kind, v.camera, [1, 1, 0.5])
    const cursor: V3 = [2, 2, 0]
    r.hover(cursor)
    r.hover(cursor)
    expect(reasonOf(r.tool)).toBeNull()
    expect(hasColor(r.rig.preview, cueColors().blocked)).toBe(false)
    const depth = r.rig.scene.undo_depth()
    r.down(cursor)
    expect(r.rig.toasts).toEqual([])
    expect(r.rig.scene.undo_depth()).toBe(depth + 1)
    r.rig.free()
  })

  it('GUARD an edge grip (plane constraint, no lock) in a Top view: NOT blocked', () => {
    const v = VIEWS[0]
    const r = start(v.kind, v.camera, [1, 0.5, 0.5]) // the +X/+Z edge grip
    const cursor: V3 = [2.5, 0.5, 0.5]
    r.hover(cursor)
    r.hover(cursor)
    expect(reasonOf(r.tool)).toBeNull()
    expect(hasColor(r.rig.preview, cueColors().blocked)).toBe(false)
    r.rig.free()
  })

  it('GUARD PERSPECTIVE, camera above and off the lock line, cursor away from the grip: NOT blocked (the lock gives a point), the click scales', () => {
    const r = start('perspective', () => makeCamera('perspective', [-1, -1, 6], [0, 1, 0], [0.5, 0.5, 0]), [0.5, 0.5, 0.5])
    // Grab came from the oblique ray; now point away from the grip's own pixel.
    const cursor: V3 = [2.5, 2, 3]
    r.hover(cursor)
    r.hover(cursor)
    expect(reasonOf(r.tool)).toBeNull()
    expect(r.tool.statusHint()).not.toContain(END_ON_REASON)
    expect(hasColor(r.rig.preview, cueColors().blocked)).toBe(false)
    const depth = r.rig.scene.undo_depth()
    r.down(cursor)
    expect(r.rig.toasts).toEqual([])
    expect(r.rig.scene.undo_depth()).toBe(depth + 1)
    r.rig.free()
  })

  it('blocked state ends with the gesture: Escape clears it and the next idle hover is not blocked', () => {
    const v = VIEWS[0]
    const r = start(v.kind, v.camera, v.grip)
    r.hover(v.empty)
    r.hover(v.empty)
    expect(reasonOf(r.tool)).toBe(END_ON_REASON)
    key(r.tool, 'Escape')
    expect(r.tool.capturingInput()).toBe(false)
    expect(reasonOf(r.tool)).toBeNull()
    expect(r.tool.statusHint()).not.toContain(END_ON_REASON)
    r.rig.free()
  })
})
