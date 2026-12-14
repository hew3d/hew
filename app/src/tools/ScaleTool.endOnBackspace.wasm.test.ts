/**
 * S37 r10 oracle (D4, D10): Backspace back to an empty buffer re-judges the
 * end-on blocked state at once.
 *
 * While a face grip is seen end-on the pointer cannot set the factor. Typing a
 * parseable factor lifts the red (a typed factor commits); when Backspace
 * empties the buffer again the pointer is the only way left, so the red and
 * the X must be back BEFORE the click, without any further pointer move (the
 * Guiding Light: blocked is shown before the click). Observable through the
 * public API: blockedReason(), statusHint(), hoverHint(), the blocked-color X.
 * Red before the fix: onKey hides the cue but never re-judges, so the state
 * read from the last pointer event is stale or off.
 */

import { beforeAll, describe, expect, it } from 'vitest'
import * as THREE from 'three'
import { ScaleTool } from './ScaleTool'
import { cueColors } from './FollowMeTool'
import type { NodeRef } from '../panels/treeModel'
import type { Ray } from '../viewport/math'
import {
  END_ON_REASON, hasColor, initKernel, key, makeBox, makeCamera, makeRig, type CamKind, type V3,
} from './endOnScaleTape.kit'

beforeAll(initKernel)

interface View { name: string; kind: CamKind; camera: () => THREE.Camera; grip: V3; empty: V3 }

const VIEWS: View[] = [
  { name: 'Top view, +Z grip', kind: 'parallel', camera: () => makeCamera('parallel', [0, 0, 50], [0, 1, 0]), grip: [0.5, 0.5, 0.5], empty: [2.5, 2, 0.5] },
  { name: 'Front view, +Y grip', kind: 'parallel', camera: () => makeCamera('parallel', [0, 50, 0], [0, 0, 1]), grip: [0.5, 1, 0.25], empty: [2.5, 1, 1.75] },
  { name: 'Right view, +X grip', kind: 'parallel', camera: () => makeCamera('parallel', [50, 0, 0], [0, 0, 1]), grip: [1, 0.5, 0.25], empty: [1, 2.5, 1.75] },
]

function obliqueRay(target: V3): Ray {
  const off: V3 = [5.3, 7.1, 11.7]
  const len = Math.hypot(...off)
  return {
    origin: [target[0] + off[0], target[1] + off[1], target[2] + off[2]],
    direction: [-off[0] / len, -off[1] / len, -off[2] / len],
  }
}

function start(view: View) {
  const rig = makeRig(view.kind, view.camera())
  const box = makeBox(rig.scene, 0, 0, 1, 1, 0.5)
  const b = Array.from(rig.scene.object_bounds(box))
  const mesh = new THREE.Mesh(new THREE.BoxGeometry(b[3] - b[0], b[4] - b[1], b[5] - b[2]))
  mesh.name = `Object_${box}`
  mesh.position.set((b[0] + b[3]) / 2, (b[1] + b[4]) / 2, (b[2] + b[5]) / 2)
  mesh.updateMatrixWorld(true)
  const objectsGroup = new THREE.Group()
  objectsGroup.add(mesh)
  const selection: NodeRef[] = [{ kind: 'object', id: box }]
  const tool = new ScaleTool(rig.scene as never, rig.preview, objectsGroup, selection, () => {}, (m: string) => rig.toasts.push(m))
  tool.activate()
  tool.updateGripScale(rig.cam, () => 0.01)
  const hover = (w: V3): void => { const { snap, ray } = rig.resolveAt(tool, w); tool.onPointerMove(snap, ray) }
  tool.onPointerMove(null, obliqueRay(view.grip))
  tool.onPointerDown(null, obliqueRay(view.grip))
  return { rig, tool, hover }
}

describe.each(VIEWS)('Scale, Backspace to an empty buffer under the end-on state: $name', (view) => {
  const redAgain = (tool: ScaleTool, preview: THREE.Group): void => {
    expect(tool.blockedReason()).toBe(END_ON_REASON)
    expect(tool.statusHint()).toContain(END_ON_REASON)
    expect(tool.hoverHint?.() ?? '').toContain(END_ON_REASON)
    expect(hasColor(preview, cueColors().blocked)).toBe(true)
  }

  it('type a factor, Backspace, NO pointer move: red and X are back at once', () => {
    const r = start(view)
    r.hover(view.empty)
    r.hover(view.empty)
    redAgain(r.tool, r.rig.preview)
    key(r.tool, '2')
    expect(r.tool.blockedReason()).toBeNull()
    expect(hasColor(r.rig.preview, cueColors().blocked)).toBe(false)
    key(r.tool, 'Backspace')
    redAgain(r.tool, r.rig.preview)
    r.rig.free()
  })

  it('type a factor, move (judged with the factor), Backspace: red and X are back at once', () => {
    const r = start(view)
    r.hover(view.empty)
    key(r.tool, '2')
    r.hover(view.empty)
    expect(r.tool.blockedReason()).toBeNull()
    key(r.tool, 'Backspace')
    redAgain(r.tool, r.rig.preview)
    r.rig.free()
  })

  it('"2", "-" then Backspace twice: the buffer is empty and red again', () => {
    const r = start(view)
    r.hover(view.empty)
    r.hover(view.empty)
    key(r.tool, '-')
    key(r.tool, '2')
    expect(r.tool.blockedReason()).toBeNull()
    key(r.tool, 'Backspace')
    key(r.tool, 'Backspace')
    redAgain(r.tool, r.rig.preview)
    r.rig.free()
  })

  it('GUARD the pointer is off the end-on state (over the grip): Backspace shows no red', () => {
    const r = start(view)
    r.hover(view.grip)
    key(r.tool, '2')
    key(r.tool, 'Backspace')
    expect(r.tool.blockedReason()).toBeNull()
    expect(hasColor(r.rig.preview, cueColors().blocked)).toBe(false)
    r.rig.free()
  })
})
