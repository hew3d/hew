/**
 * Audit reproductions for the Move tool, against the real compiled kernel.
 * Each test asserts the behavior a person should see and fails today.
 */

import { beforeAll, beforeEach, describe, expect, it, vi } from 'vitest'
import * as THREE from 'three'
import { Scene } from '../wasm/pkg/wasm_api.js'
import { MoveTool } from './MoveTool'
import { initKernel, key, makeBox } from './endOnRed.kit'
import { ctxGround, draftRef } from './planeUnits'
import { setCopiesLinked } from '../settings/editing'
import type { Snap } from './types'
import type { Ray } from '../viewport/math'
import type { NodeRef } from '../panels/treeModel'
import type { CopyState } from './copyMode'

vi.mock('../platform', async (importOriginal) => {
  const actual = await importOriginal<typeof import('../platform')>()
  return { ...actual, isMac: true, COPY_MODIFIER_KEY: 'Alt', COPY_MODIFIER_LABEL: 'Option' }
})

beforeAll(initKernel)
beforeEach(() => setCopiesLinked(false))

const ray: Ray = { origin: [0, 0, 5], direction: [0, 0, -1] }
const at = (x: number, y = 0, z = 0): Snap => ({ x, y, z, kind: 'ground' })
const obj = (id: bigint): NodeRef => ({ kind: 'object', id })
const type = (tool: MoveTool, text: string): void => {
  for (const ch of text) key(tool, ch)
}

function makeTool(scene: Scene, selection: NodeRef[]) {
  const preview = new THREE.Group()
  const toasts: string[] = []
  const badges: CopyState[] = []
  const measurements: { text: string; blocked: unknown }[] = []
  const tool = new MoveTool(
    scene as never,
    preview,
    null,
    selection,
    () => {},
    (m: string) => toasts.push(m),
    (text: string, opts?: { blocked?: unknown }) => measurements.push({ text, blocked: opts?.blocked }),
    null,
    (s: CopyState) => badges.push(s),
  )
  return { tool, toasts, badges, measurements, preview }
}

/** The host's Undo: end post-commit windows, undo, tell the tool. */
function hostUndo(scene: Scene, tool: MoveTool): void {
  const t = tool as unknown as { endRetype?(): void; onHistoryChanged?(): void; onDocumentChanged?(): void }
  t.endRetype?.()
  scene.scene_undo().free()
  t.onHistoryChanged?.()
  t.onDocumentChanged?.()
  tool.setSelection([])
}

const xRange = (scene: Scene, id: bigint): [number, number] => {
  const p = scene.object_mesh(id).positions()
  const xs: number[] = []
  for (let i = 0; i < p.length; i += 3) xs.push(p[i])
  return [Math.min(...xs), Math.max(...xs)]
}

describe('MoveTool audit', () => {
  // B1
  it('an array typed after a copy that added nothing leaves earlier work alone', () => {
    const scene = new Scene()
    const sketch = scene.begin_sketch_on_plane(0, 0, 0, 0, 0, 1)
    const c: [number, number][] = [[0, 0], [1, 0], [1, 1], [0, 1]]
    for (let i = 0; i < 4; i++) {
      const a = c[i]
      const b = c[(i + 1) % 4]
      scene.sketch_add_segment(sketch, a[0], a[1], 0, b[0], b[1], 0)
    }
    const box = makeBox(scene, 5, 5, 6, 6, 1) // the last thing done before the copy
    const ctx = ctxGround()
    const units = JSON.parse(scene.plane_units_json(ctx)) as {
      units: { edges: { key: string; a: number[]; b: number[] }[] }[]
    }
    const left = units.units
      .flatMap((u) => u.edges)
      .find((e) => Math.abs(e.a[0]) < 1e-9 && Math.abs(e.b[0]) < 1e-9)!
    const { tool } = makeTool(scene, [draftRef('draft-edge', ctx, left.key)])
    key(tool, 'Alt') // copy
    tool.onPointerDown(at(0, 0), ray)
    tool.onPointerMove(at(1, 0), ray)
    tool.onPointerDown(at(1, 0), ray) // the copy lands on the edge already there
    type(tool, '3x')
    key(tool, 'Enter')
    expect(Array.from(scene.object_ids())).toContain(box)
    scene.free()
  })

  // B2
  it('a gesture begun before another document is opened does not move anything in it', () => {
    const other = new Scene()
    makeBox(other, 3, 3, 4, 4, 1)
    const bytes = other.save()
    other.free()

    const scene = new Scene()
    const box = makeBox(scene, 0, 0, 1, 1, 1)
    const { tool, toasts } = makeTool(scene, [obj(box)])
    tool.onPointerDown(at(0, 0), ray)
    // Open: the document is replaced, the tool is reset, the selection cleared.
    scene.load(bytes)
    ;(tool as unknown as { onDocumentReset?(): void }).onDocumentReset?.()
    tool.setSelection([])
    const before = scene.state_hash()
    tool.onPointerDown(at(2, 0), ray)
    expect(scene.state_hash()).toBe(before)
    expect(toasts.filter((m) => m.includes('no longer'))).toEqual([])
    scene.free()
  })

  // B4
  it('turning copy off mid-gesture still moves the unlocked part of the selection', () => {
    const scene = new Scene()
    const free = makeBox(scene, 0, 0, 1, 1, 1)
    const locked = makeBox(scene, 3, 0, 4, 1, 1)
    scene.set_nodes_locked(new Uint8Array([0]), new BigUint64Array([locked]), true)
    const { tool } = makeTool(scene, [obj(free), obj(locked)])
    key(tool, 'Alt') // copy
    tool.onPointerDown(at(0, 0), ray)
    key(tool, 'Alt') // other copy kind
    key(tool, 'Alt') // plain move
    tool.onPointerMove(at(0, 2), ray)
    tool.onPointerDown(at(0, 2), ray)
    const p = scene.object_mesh(free).positions()
    const ys = Array.from({ length: p.length / 3 }, (_, i) => p[i * 3 + 1])
    expect(Math.min(...ys)).toBeCloseTo(2, 6)
    scene.free()
  })

  // B6
  // B6 held: taking the move back or saying why needs a decision.
  it.fails('a typed zero after a move is answered, not swallowed', () => {
    const scene = new Scene()
    const box = makeBox(scene, 0, 0, 1, 1, 1)
    const { tool, toasts, measurements } = makeTool(scene, [obj(box)])
    tool.onPointerDown(at(0, 0), ray)
    key(tool, 'ArrowRight')
    type(tool, '2')
    key(tool, 'Enter')
    type(tool, '0')
    measurements.length = 0
    key(tool, 'Enter')
    const movedBack = Math.abs(xRange(scene, box)[0]) < 1e-6
    const toldWhy = toasts.length > 0 || measurements.some((m) => m.blocked !== undefined)
    expect(movedBack || toldWhy).toBe(true)
    scene.free()
  })

  // B10
  it('Undo during a move ends it, so the next click is not refused', () => {
    const scene = new Scene()
    const box = makeBox(scene, 0, 0, 1, 1, 1)
    const { tool, toasts } = makeTool(scene, [obj(box)])
    tool.onPointerDown(at(0, 0), ray)
    hostUndo(scene, tool) // takes the box away
    tool.onPointerMove(at(2, 0), ray)
    tool.onPointerDown(at(2, 0), ray)
    // With the gesture over, a click on nothing may ask for an object.
    expect(toasts.filter((m) => m.includes('no longer'))).toEqual([])
    scene.free()
  })

  // B14
  // B14 held: badge or window behavior needs a decision.
  it.fails('the cursor copy badge matches what a typed distance then does', () => {
    const scene = new Scene()
    const box = makeBox(scene, 0, 0, 1, 1, 1)
    const { tool, badges } = makeTool(scene, [obj(box)])
    tool.onPointerDown(at(0, 0), ray)
    key(tool, 'ArrowRight')
    type(tool, '2')
    key(tool, 'Enter') // a plain move; the retype window is open
    key(tool, 'Alt') // the badge now shows "+"
    const badgeSaysCopy = tool.currentCopyState() !== 'off' && badges.at(-1) !== 'off'
    type(tool, '3')
    key(tool, 'Enter')
    const copied = scene.object_ids().length > 1
    expect(copied).toBe(badgeSaysCopy)
    scene.free()
  })

  // B17
  it('a grid arrow along the move is not silently swapped for another direction', () => {
    const scene = new Scene()
    const box = makeBox(scene, 0, 0, 1, 1, 1)
    const { tool, toasts, measurements } = makeTool(scene, [obj(box)])
    key(tool, 'Alt') // copy
    tool.onPointerDown(at(0, 0), ray)
    key(tool, 'ArrowRight')
    type(tool, '2')
    key(tool, 'Enter')
    measurements.length = 0
    key(tool, 'ArrowRight') // rows along the move: impossible
    type(tool, '3x,2x')
    key(tool, 'Enter')
    const told = toasts.length > 0 || measurements.some((m) => m.blocked !== undefined)
    expect(told).toBe(true)
    scene.free()
  })

  // B18
  it('a tiny typed distance along a lock is not answered with advice to lock an axis', () => {
    const scene = new Scene()
    const box = makeBox(scene, 0, 0, 1, 1, 1)
    const { tool, toasts } = makeTool(scene, [obj(box)])
    tool.onPointerDown(at(0, 0), ray)
    key(tool, 'ArrowRight')
    type(tool, '0.0000000001') // metres: the default unit of these tests
    key(tool, 'Enter')
    expect(toasts.filter((m) => m.includes('lock an axis'))).toEqual([])
    scene.free()
  })

  // B9
  it('a member of a component edited in place gets a ghost while it moves', () => {
    const scene = new Scene()
    const box = makeBox(scene, 0, 0, 1, 1, 1)
    scene.make_component(new Uint8Array([0]), new BigUint64Array([box]))
    const [inst] = Array.from(scene.instance_ids())
    const [member] = Array.from(scene.component_member_objects(scene.instance_def(inst)!))
    const placement = new THREE.Group()
    const mesh = new THREE.Mesh(new THREE.BoxGeometry(1, 1, 1), new THREE.MeshBasicMaterial())
    mesh.name = `InstanceFace_${inst}_${member}_0`
    placement.add(mesh)
    const preview = new THREE.Group()
    const tool = new MoveTool(
      scene as never, preview, new THREE.Group(), [obj(member)], () => {}, () => {},
      () => {}, (id: bigint) => (id === inst ? placement : null),
    )
    tool.setEditContext({ kind: 'instance', id: inst, component: scene.instance_def(inst) as bigint })
    tool.setSelection([obj(member)])
    tool.onPointerDown(at(0, 0), ray)
    tool.onPointerMove(at(2, 0), ray)
    let ghosts = 0
    preview.traverse((o) => { if (o instanceof THREE.Mesh && o.name === mesh.name) ghosts++ })
    expect(ghosts).toBeGreaterThan(0)
    scene.free()
  })
})
