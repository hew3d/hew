/**
 * S37 r11 oracle (M21, Scale): a typed factor under the end-on red state
 * KEEPS ITS SIGN. A face grip seen end-on, type -2, Enter: the box mirrors
 * through the pivot face along the grip's axis (the sign of a factor on a
 * drag through the anchor mirrors too); type 2: it grows away from the pivot.
 *
 * AMBIGUITY for the lead: for a scale the "distance" is a factor, so "keeps
 * its sign" is read as: a negative bare factor mirrors, as it does with no
 * lock. If the ruling means something else for Scale, drop this file.
 * Assumed API: none new.
 */

import { beforeAll, describe, expect, it } from 'vitest'
import * as THREE from 'three'
import { ScaleTool } from './ScaleTool'
import type { NodeRef } from '../panels/treeModel'
import type { Ray } from '../viewport/math'
import {
  END_ON_REASON, initKernel, key, makeBox, makeCamera, makeRig, type CamKind, type V3,
} from './endOnScaleTape.kit'

beforeAll(initKernel)

interface View { name: string; kind: CamKind; camera: () => THREE.Camera; grip: V3; axis: 0 | 1 | 2; empty: V3 }

// Box A: x 0..1, y 0..1, z 0..0.5; the pivot is the opposite face (0 on every axis).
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

describe.each(VIEWS)('Scale, typed sign under the end-on state: $name', (view) => {
  function typeAndEnter(text: string) {
    const rig = makeRig(view.kind, view.camera())
    const box = makeBox(rig.scene, 0, 0, 1, 1, 0.5)
    const b0 = Array.from(rig.scene.object_bounds(box))
    const mesh = new THREE.Mesh(new THREE.BoxGeometry(b0[3] - b0[0], b0[4] - b0[1], b0[5] - b0[2]))
    mesh.name = `Object_${box}`
    mesh.position.set((b0[0] + b0[3]) / 2, (b0[1] + b0[4]) / 2, (b0[2] + b0[5]) / 2)
    mesh.updateMatrixWorld(true)
    const objectsGroup = new THREE.Group()
    objectsGroup.add(mesh)
    const selection: NodeRef[] = [{ kind: 'object', id: box }]
    const tool = new ScaleTool(rig.scene as never, rig.preview, objectsGroup, selection, () => {}, (m: string) => rig.toasts.push(m))
    tool.activate()
    tool.updateGripScale(rig.cam, () => 0.01)
    tool.onPointerMove(null, obliqueRay(view.grip))
    tool.onPointerDown(null, obliqueRay(view.grip))
    const hover = (w: V3): void => { const { snap, ray } = rig.resolveAt(tool, w); tool.onPointerMove(snap, ray) }
    hover(view.empty)
    hover(view.empty)
    expect(tool.blockedReason()).toBe(END_ON_REASON) // the state under test is on
    for (const ch of text) key(tool, ch)
    key(tool, 'Enter')
    const b = Array.from(rig.scene.object_bounds(box))
    const toasts = rig.toasts
    const open = tool.capturingInput()
    rig.free()
    return { b, toasts, open }
  }

  it('a NEGATIVE typed factor mirrors through the pivot face', () => {
    const r = typeAndEnter('-2')
    expect(r.toasts).toEqual([])
    expect(r.open).toBe(false)
    expect(r.b[view.axis]).toBeCloseTo(-2 * view.grip[view.axis], 6)
    expect(r.b[3 + view.axis]).toBeCloseTo(0, 6)
  })

  it('GUARD a positive typed factor grows away from the pivot face', () => {
    const r = typeAndEnter('2')
    expect(r.toasts).toEqual([])
    expect(r.open).toBe(false)
    expect(r.b[view.axis]).toBeCloseTo(0, 6)
    expect(r.b[3 + view.axis]).toBeCloseTo(2 * view.grip[view.axis], 6)
  })
})
