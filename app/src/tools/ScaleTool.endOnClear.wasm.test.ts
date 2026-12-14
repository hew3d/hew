/**
 * S37 r11 oracle (T7, Scale): the end-on cue clears when a typed factor is
 * refused by the kernel, and when it commits. Scale parses a typed factor into
 * a non-blocked state, then commits, so these are expected GREEN today
 * (controls). Refusal path: an injected throw in transform_selection (the
 * catch in _commit toasts). The typed buffer is not asserted.
 */

import { beforeAll, describe, expect, it, vi } from 'vitest'
import * as THREE from 'three'
import { ScaleTool } from './ScaleTool'
import { cueColors } from './FollowMeTool'
import type { NodeRef } from '../panels/treeModel'
import type { Ray } from '../viewport/math'
import {
  END_ON_REASON, hasColor, initKernel, key, makeBox, makeCamera, makeRig, type V3,
} from './endOnScaleTape.kit'

beforeAll(initKernel)

function obliqueRay(target: V3): Ray {
  const off: V3 = [5.3, 7.1, 11.7]
  const len = Math.hypot(...off)
  return {
    origin: [target[0] + off[0], target[1] + off[1], target[2] + off[2]],
    direction: [-off[0] / len, -off[1] / len, -off[2] / len],
  }
}

const GRIP: V3 = [0.5, 0.5, 0.5]
const EMPTY: V3 = [2.5, 2, 0.5]

function start(refuse: boolean) {
  const rig = makeRig('parallel', makeCamera('parallel', [0, 0, 50], [0, 1, 0]))
  const box = makeBox(rig.scene, 0, 0, 1, 1, 0.5)
  const real = rig.scene.transform_selection.bind(rig.scene)
  let calls = 0
  vi.spyOn(rig.scene, 'transform_selection').mockImplementation((...args: unknown[]) => {
    calls += 1
    if (refuse) throw new Error('{"code":"Unknown"}')
    return (real as (...a: unknown[]) => unknown)(...args) as never
  })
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
  tool.onPointerMove(null, obliqueRay(GRIP))
  tool.onPointerDown(null, obliqueRay(GRIP))
  const { snap, ray } = rig.resolveAt(tool, EMPTY)
  tool.onPointerMove(snap, ray)
  tool.onPointerMove(snap, ray)
  expect(tool.blockedReason()).toBe(END_ON_REASON)
  return { rig, tool, calls: () => calls }
}

describe('Scale, the cue clears when a typed factor is refused or commits (Top view, +Z grip)', () => {
  const cueGone = (tool: ScaleTool, preview: THREE.Group): void => {
    expect(tool.blockedReason()).toBeNull()
    expect(tool.statusHint()).not.toContain(END_ON_REASON)
    expect(hasColor(preview, cueColors().blocked)).toBe(false)
  }

  it('GUARD a kernel-refused typed factor: toast, and the cue is gone', () => {
    const r = start(true)
    key(r.tool, '2')
    key(r.tool, 'Enter')
    expect(r.calls()).toBeGreaterThan(0)
    expect(r.rig.toasts).toHaveLength(1)
    cueGone(r.tool, r.rig.preview)
    r.rig.free()
  })

  it('GUARD a typed factor that commits: the cue is gone', () => {
    const r = start(false)
    key(r.tool, '2')
    key(r.tool, 'Enter')
    expect(r.rig.toasts).toEqual([])
    cueGone(r.tool, r.rig.preview)
    r.rig.free()
  })
})
