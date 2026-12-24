/**
 * Audit reproductions for the Rotate tool, against the real compiled kernel.
 * Each test asserts the behavior a person should see and fails today.
 */

import { beforeAll, beforeEach, describe, expect, it, vi } from 'vitest'
import * as THREE from 'three'
import { Scene } from '../wasm/pkg/wasm_api.js'
import { RotateTool } from './RotateTool'
import { initKernel, key, makeBox } from './endOnRed.kit'
import { setCopiesLinked } from '../settings/editing'
import type { Snap } from './types'
import type { Ray } from '../viewport/math'
import type { NodeRef } from '../panels/treeModel'

vi.mock('../platform', async (importOriginal) => {
  const actual = await importOriginal<typeof import('../platform')>()
  return { ...actual, isMac: true, COPY_MODIFIER_KEY: 'Alt', COPY_MODIFIER_LABEL: 'Option' }
})

beforeAll(initKernel)
beforeEach(() => setCopiesLinked(false))

const ray: Ray = { origin: [20, 20, 5], direction: [0, 0, -1] }
const at = (x: number, y = 0, z = 0): Snap => ({ x, y, z, kind: 'ground' })
const obj = (id: bigint): NodeRef => ({ kind: 'object', id })
const type = (tool: RotateTool, text: string): void => {
  for (const ch of text) key(tool, ch)
}

function makeTool(scene: Scene, selection: NodeRef[]) {
  const toasts: string[] = []
  const measurements: { text: string; blocked: unknown }[] = []
  const tool = new RotateTool(
    scene as never,
    new THREE.Group(),
    null,
    selection,
    () => {},
    (m: string) => toasts.push(m),
    null,
    (text: string, opts?: { blocked?: unknown }) => measurements.push({ text, blocked: opts?.blocked }),
  )
  return { tool, toasts, measurements }
}

const bounds = (scene: Scene, id: bigint): number[] => {
  const p = scene.object_mesh(id).positions()
  const min = [Infinity, Infinity, Infinity]
  const max = [-Infinity, -Infinity, -Infinity]
  for (let i = 0; i < p.length; i++) {
    min[i % 3] = Math.min(min[i % 3], p[i])
    max[i % 3] = Math.max(max[i % 3], p[i])
  }
  return [...min, ...max].map((v) => Math.round(v * 1e4) / 1e4 + 0)
}

/** Pivot at the origin, reference along +X, typed angle. */
function rotateTyped(tool: RotateTool, deg: string): void {
  tool.onPointerDown(at(0, 0), ray)
  tool.onPointerDown(at(1, 0), ray)
  type(tool, deg)
  key(tool, 'Enter')
}

describe('RotateTool audit', () => {
  // B6
  // B6 held: taking the rotation back or saying why needs a decision.
  it.fails('a typed zero angle after a rotation is answered, not swallowed', () => {
    const scene = new Scene()
    const box = makeBox(scene, 1, 0, 2, 1, 1)
    const start = bounds(scene, box)
    const { tool, toasts, measurements } = makeTool(scene, [obj(box)])
    rotateTyped(tool, '90')
    type(tool, '0')
    measurements.length = 0
    key(tool, 'Enter')
    const turnedBack = bounds(scene, box).every((v, i) => v === start[i])
    const toldWhy = toasts.length > 0 || measurements.some((m) => m.blocked !== undefined)
    expect(turnedBack || toldWhy).toBe(true)
    scene.free()
  })

  // B7
  it('a pivot on a face of a turned component takes the axis of the face as seen', () => {
    const scene = new Scene()
    const box = makeBox(scene, 0, 0, 1, 1, 0.5)
    scene.make_component(new Uint8Array([0]), new BigUint64Array([box]))
    const [inst] = Array.from(scene.instance_ids())
    // Stand the placement up: a quarter turn about +X.
    scene.transform_instance(inst, new Float64Array([1, 0, 0, 0, 0, 0, -1, 0, 0, 1, 0, 0]))
    const look: Ray = { origin: [0.5, -5, 0.5], direction: [0, 1, 0] }
    const pick = scene.pick_face(...look.origin, ...look.direction)!
    const snap: Snap = {
      x: 0.5, y: -0.5, z: 0.5, kind: 'face', elementKind: 'face',
      object: pick.object(), element: pick.face(), instance: pick.instance(),
    } as Snap
    const { tool } = makeTool(scene, [{ kind: 'instance', id: inst }])
    tool.onPointerDown(snap, look)
    tool.onPointerDown(at(1.5, -0.5, 0.5), look)
    type(tool, '30')
    key(tool, 'Enter')
    // Turning about the clicked face's normal (world -Y) keeps the placement's
    // local +Z pointing along world -Y.
    const m = scene.instance_pose(inst)!
    expect([m[2], m[6], m[10]].map((v) => Math.round(v * 1e6) / 1e6 + 0)).toEqual([0, -1, 0])
    scene.free()
  })

  // B8
  it('an arrow pressed right after a rotation locks the axis of the next one', () => {
    const scene = new Scene()
    const box = makeBox(scene, 1, 0, 2, 1, 1)
    const { tool } = makeTool(scene, [obj(box)])
    rotateTyped(tool, '90')
    const zRange = (): number[] => [bounds(scene, box)[2], bounds(scene, box)[5]]
    key(tool, 'ArrowRight') // lock red for the next rotation
    tool.setSelection([obj(box)])
    tool.onPointerDown(at(0, 0), ray)
    tool.onPointerDown(at(0, 1), ray)
    type(tool, '90')
    key(tool, 'Enter')
    // About red the box leaves its 0..1 height; about blue it would keep it.
    expect(zRange()).not.toEqual([0, 1])
    scene.free()
  })

  // B10
  it('Undo during a rotation ends it, so the next click is not refused', () => {
    const scene = new Scene()
    const box = makeBox(scene, 1, 0, 2, 1, 1)
    const { tool, toasts } = makeTool(scene, [obj(box)])
    tool.onPointerDown(at(0, 0), ray)
    tool.onPointerDown(at(1, 0), ray)
    const t = tool as unknown as { endRetype?(): void; onHistoryChanged?(): void; onDocumentChanged?(): void }
    t.endRetype?.()
    scene.scene_undo().free() // takes the box away
    t.onHistoryChanged?.()
    t.onDocumentChanged?.()
    tool.setSelection([])
    tool.onPointerMove(at(0, 1), ray)
    tool.onPointerDown(at(0, 1), ray)
    // With the gesture over, a click on nothing may ask for an object.
    expect(toasts.filter((m) => m.includes('no longer'))).toEqual([])
    scene.free()
  })

  // B12
  // B12 held: a new blocked state and its wording need a decision.
  it.fails('a reference point on the rotation axis is shown as unusable before the click', () => {
    const scene = new Scene()
    const box = makeBox(scene, 1, 0, 2, 1, 1)
    const { tool } = makeTool(scene, [obj(box)])
    key(tool, 'ArrowUp')
    tool.onPointerDown(at(0, 0, 0), ray)
    tool.onPointerMove(at(0, 0, 1), ray)
    const t = tool as unknown as { blockedReason?(): string | null; hoverHint?(): string | null }
    expect(t.blockedReason?.() ?? t.hoverHint?.() ?? null).not.toBeNull()
    scene.free()
  })

  it.each(['°', '*'])('a Shift held to type %s in the retype window locks no axis', (ch) => {
    const scene = new Scene()
    const box = makeBox(scene, 1, 0, 2, 1, 1)
    const { tool } = makeTool(scene, [obj(box)])
    rotateTyped(tool, '90')
    const locked = (): unknown => (tool as unknown as { lockedNormal: unknown }).lockedNormal
    const shifted = (k: string): void =>
      tool.onKey({ key: k, shiftKey: true, repeat: false, preventDefault: () => {} } as unknown as KeyboardEvent)
    shifted('Shift')
    shifted(ch)
    expect(locked()).toBeNull()
    scene.free()
  })
})
