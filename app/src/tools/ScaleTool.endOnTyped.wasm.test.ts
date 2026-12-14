/**
 * S37 round-9 oracle (M3): a typed factor commits under the end-on red state.
 *
 * Decision (standing, and how 47077fb6 behaved): while a face grip is seen
 * end-on, the PEOPLE'S pointer cannot set the factor, but a typed factor
 * still can, by Enter and by a click alike. So:
 *  - a typed factor in the buffer plus a click while the face grip is end-on
 *    commits the typed factor (bounds change per the factor, history +1, no
 *    toast, the gesture ends);
 *  - while a typed factor parses, blockedReason() is null (no red, no reason
 *    in the status bar), also after a further hover;
 *  - with an unparseable or empty buffer the click still does nothing (no
 *    change, no history, no toast, the drag stays open, still red).
 *
 * Observable through the public API only; the e2e style is not cheap here
 * (it needs the whole viewport), so only the wasm rig is used.
 * The click-commit and blockedReason cases were red before the fix; the others GUARD.
 */

import { beforeAll, describe, expect, it } from 'vitest'
import * as THREE from 'three'
import { ScaleTool } from './ScaleTool'
import type { NodeRef } from '../panels/treeModel'
import type { Ray } from '../viewport/math'
import {
  END_ON_REASON, initKernel, key, makeBox, makeCamera, makeRig, type CamKind, type Rig, type V3,
} from './endOnScaleTape.kit'

beforeAll(initKernel)

interface View {
  name: string
  kind: CamKind
  camera: () => THREE.Camera
  grip: V3
  axis: 0 | 1 | 2
  empty: V3
}

// Box A: x 0..1, y 0..1, z 0..0.5; the pivot is the opposite face.
const VIEWS: View[] = [
  { name: 'Top view, +Z grip', kind: 'parallel', camera: () => makeCamera('parallel', [0, 0, 50], [0, 1, 0]), grip: [0.5, 0.5, 0.5], axis: 2, empty: [2.5, 2, 0.5] },
  { name: 'Front view, +Y grip', kind: 'parallel', camera: () => makeCamera('parallel', [0, 50, 0], [0, 0, 1]), grip: [0.5, 1, 0.25], axis: 1, empty: [2.5, 1, 1.75] },
  { name: 'Right view, +X grip', kind: 'parallel', camera: () => makeCamera('parallel', [50, 0, 0], [0, 0, 1]), grip: [1, 0.5, 0.25], axis: 0, empty: [1, 2.5, 1.75] },
]

function obliqueRay(target: V3): Ray {
  const off: V3 = [5.3, 7.1, 11.7]
  const len = Math.hypot(...off)
  return {
    origin: [target[0] + off[0], target[1] + off[1], target[2] + off[2]],
    direction: [-off[0] / len, -off[1] / len, -off[2] / len],
  }
}

interface Run {
  rig: Rig
  tool: ScaleTool
  commits: { n: number }
  hover: (w: V3) => void
  down: (w: V3) => void
  bounds: () => number[]
}

function start(view: View): Run {
  const rig = makeRig(view.kind, view.camera())
  const box = makeBox(rig.scene, 0, 0, 1, 1, 0.5)
  const bounds = (): number[] => Array.from(rig.scene.object_bounds(box))
  const b = bounds()
  const mesh = new THREE.Mesh(new THREE.BoxGeometry(b[3] - b[0], b[4] - b[1], b[5] - b[2]))
  mesh.name = `Object_${box}`
  mesh.position.set((b[0] + b[3]) / 2, (b[1] + b[4]) / 2, (b[2] + b[5]) / 2)
  mesh.updateMatrixWorld(true)
  const objectsGroup = new THREE.Group()
  objectsGroup.add(mesh)
  const commits = { n: 0 }
  const selection: NodeRef[] = [{ kind: 'object', id: box }]
  const tool = new ScaleTool(
    rig.scene as never, rig.preview, objectsGroup, selection, () => { commits.n += 1 }, (m: string) => rig.toasts.push(m),
  )
  tool.activate()
  tool.updateGripScale(rig.cam, () => 0.01)
  const hover = (w: V3): void => {
    const { snap, ray } = rig.resolveAt(tool, w)
    tool.onPointerMove(snap, ray)
  }
  const down = (w: V3): void => {
    const { snap, ray } = rig.resolveAt(tool, w)
    tool.onPointerDown(snap, ray)
  }
  tool.onPointerMove(null, obliqueRay(view.grip))
  tool.onPointerDown(null, obliqueRay(view.grip))
  return { rig, tool, commits, hover, down, bounds }
}

const reasonOf = (tool: ScaleTool): string | null => tool.blockedReason()

describe.each(VIEWS)('Scale, typed factor under the end-on state: $name', (view) => {
  it('GUARD sanity: with nothing typed the hover is red', () => {
    const r = start(view)
    r.hover(view.empty)
    r.hover(view.empty)
    expect(reasonOf(r.tool)).toBe(END_ON_REASON)
    r.rig.free()
  })

  it('a typed factor and a CLICK commit the typed factor (as Enter does): bounds, history +1, no toast', () => {
    const r = start(view)
    r.hover(view.empty)
    r.hover(view.empty)
    const depth = r.rig.scene.undo_depth()
    const b0 = r.bounds()
    key(r.tool, '2')
    r.down(view.empty)
    expect(r.rig.toasts).toEqual([])
    expect(r.rig.scene.undo_depth()).toBe(depth + 1) // was unchanged before the fix (click ignored)
    const b = r.bounds()
    expect(b[3 + view.axis]).toBeCloseTo(2 * view.grip[view.axis], 6)
    for (const i of [0, 1, 2].filter((i) => i !== view.axis)) {
      expect(b[i]).toBeCloseTo(b0[i], 9)
      expect(b[3 + i]).toBeCloseTo(b0[3 + i], 9)
    }
    expect(r.tool.capturingInput()).toBe(false)
    r.rig.free()
  })

  it('while a typed factor parses, blockedReason() is null, also after a further hover', () => {
    const r = start(view)
    r.hover(view.empty)
    r.hover(view.empty)
    key(r.tool, '2')
    expect(reasonOf(r.tool)).toBeNull() // was the reason before the fix
    expect(r.tool.statusHint()).not.toContain(END_ON_REASON)
    r.hover(view.empty)
    expect(reasonOf(r.tool)).toBeNull()
    expect(r.tool.hoverHint?.() ?? '').not.toContain(END_ON_REASON)
    r.rig.free()
  })

  it('GUARD Enter commits the typed factor', () => {
    const r = start(view)
    r.hover(view.empty)
    r.hover(view.empty)
    const depth = r.rig.scene.undo_depth()
    key(r.tool, '2')
    key(r.tool, 'Enter')
    expect(r.rig.scene.undo_depth()).toBe(depth + 1)
    expect(r.bounds()[3 + view.axis]).toBeCloseTo(2 * view.grip[view.axis], 6)
    r.rig.free()
  })

  it('GUARD an empty buffer: the click does nothing, the drag stays open, still red', () => {
    const r = start(view)
    r.hover(view.empty)
    r.hover(view.empty)
    const depth = r.rig.scene.undo_depth()
    const b0 = r.bounds()
    r.down(view.empty)
    expect(r.rig.toasts).toEqual([])
    expect(r.rig.scene.undo_depth()).toBe(depth)
    expect(r.bounds()).toEqual(b0)
    expect(r.tool.capturingInput()).toBe(true)
    expect(reasonOf(r.tool)).toBe(END_ON_REASON)
    r.rig.free()
  })

  it('an unparseable buffer ("-"): the click does nothing, the drag stays open, still red', () => {
    const r = start(view)
    r.hover(view.empty)
    r.hover(view.empty)
    key(r.tool, '-')
    const depth = r.rig.scene.undo_depth()
    const b0 = r.bounds()
    expect(reasonOf(r.tool)).toBe(END_ON_REASON) // nothing parses, so nothing lifts the red
    r.down(view.empty)
    expect(r.rig.toasts).toEqual([])
    expect(r.rig.scene.undo_depth()).toBe(depth)
    expect(r.bounds()).toEqual(b0)
    expect(r.tool.capturingInput()).toBe(true)
    r.rig.free()
  })
})
