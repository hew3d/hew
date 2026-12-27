/**
 * Scale against the real compiled wasm kernel: undo and document swaps under
 * a live tool, parallel views, locks, drawn shapes and components.
 */

import { beforeAll, describe, expect, it } from 'vitest'
import * as THREE from 'three'
import { ScaleTool } from './ScaleTool'
import { initKernel, makeBox, makeCamera, makeRig, type V3 } from './endOnScaleTape.kit'
import { ctxOfPlane, draftRef, invalidatePlaneUnits, readPlaneUnits } from './planeUnits'
import type { NodeRef } from '../panels/treeModel'
import type { Scene } from '../wasm/pkg/wasm_api.js'
import type { Scene as WasmScene } from '../wasm/loader'
import type { Ray } from '../viewport/math'
import type { Snap, Tool } from './types'

beforeAll(initKernel)

const obj = (id: bigint): NodeRef => ({ kind: 'object', id })
const shiftX = (x: number) => new Float64Array([1, 0, 0, x, 0, 1, 0, 0, 0, 0, 1, 0])

function rayAt(target: V3): Ray {
  const off: V3 = [5.3, 7.1, 11.7]
  const len = Math.hypot(...off)
  return {
    origin: [target[0] + off[0], target[1] + off[1], target[2] + off[2]],
    direction: [-off[0] / len, -off[1] / len, -off[2] / len],
  }
}
const snapAt = (p: V3): Snap => ({ x: p[0], y: p[1], z: p[2], kind: 'ground' })

/** The rendered meshes, rebuilt from the kernel as SceneRenderer does. */
function render(scene: Scene, group: THREE.Group): void {
  group.clear()
  for (const id of scene.object_ids()) {
    const b = scene.object_bounds(id, undefined)
    const mesh = new THREE.Mesh(new THREE.BoxGeometry(b[3] - b[0], b[4] - b[1], b[5] - b[2]))
    mesh.name = `Object_${id}`
    mesh.position.set((b[0] + b[3]) / 2, (b[1] + b[4]) / 2, (b[2] + b[5]) / 2)
    mesh.updateMatrixWorld(true)
    group.add(mesh)
  }
}

function make(scene: Scene, selection: NodeRef[], instanceGroup: ((id: bigint) => THREE.Group | null) | null = null) {
  const objects = new THREE.Group()
  render(scene, objects)
  const preview = new THREE.Group()
  const toasts: string[] = []
  const tool = new ScaleTool(
    scene as unknown as WasmScene, preview, objects, selection, () => render(scene, objects), (m) => toasts.push(m), instanceGroup,
  )
  tool.activate()
  return { tool, objects, preview, toasts }
}

/** What the host does for Undo: disarm, undo, redraw, tell the tool. */
function hostUndo(scene: Scene, tool: ScaleTool, objects: THREE.Group): void {
  tool.endRetype()
  scene.scene_undo().free()
  render(scene, objects)
  ;(tool as unknown as { onHistoryChanged?: () => void }).onHistoryChanged?.()
}

function gizmoBox(preview: THREE.Group): THREE.Box3 {
  const gizmo = preview.getObjectByName('ScaleGizmo') as THREE.Group
  return (gizmo.children[0] as THREE.Box3Helper).box
}

const bounds = (scene: Scene, id: bigint) => Array.from(scene.object_bounds(id, undefined))

const typeText = (tool: ScaleTool, text: string): void => {
  for (const ch of text) tool.onKey({ key: ch } as KeyboardEvent)
}
const enter = (tool: ScaleTool): void => tool.onKey({ key: 'Enter' } as KeyboardEvent)

describe('ScaleTool audit: undo and document swaps', () => {
  // C16
  it('a drag open across Undo never scales about the pre-undo anchor', () => {
    const scene = makeRig('parallel', makeCamera('parallel', [0, 0, 50], [0, 1, 0])).scene
    const box = makeBox(scene, 0, 0, 1, 1, 0.5)
    scene.transform_selection(new Uint8Array([0]), new BigUint64Array([box]), new BigUint64Array(0), shiftX(5))
    const t = make(scene, [obj(box)])
    const grip: V3 = [6, 0.5, 0.25]
    t.tool.onPointerDown(snapAt(grip), rayAt(grip))
    expect(t.tool.capturingInput()).toBe(true)
    hostUndo(scene, t.tool, t.objects)
    expect(bounds(scene, box)[0]).toBeCloseTo(0, 9)
    t.tool.onPointerDown(snapAt([7, 0.5, 0.25]), rayAt([7, 0.5, 0.25]))
    // The box is where the undo put it: either untouched, or scaled from its
    // own far face.
    expect(bounds(scene, box)[0]).toBeCloseTo(0, 6)
  })

  // C22
  it('the idle box and handles follow the geometry after Undo', () => {
    const scene = makeRig('parallel', makeCamera('parallel', [0, 0, 50], [0, 1, 0])).scene
    const box = makeBox(scene, 0, 0, 1, 1, 0.5)
    const t = make(scene, [obj(box)])
    const grip: V3 = [1, 0.5, 0.25]
    t.tool.onPointerDown(snapAt(grip), rayAt(grip))
    typeText(t.tool, '2')
    enter(t.tool)
    expect(gizmoBox(t.preview).max.x).toBeCloseTo(2, 6)
    hostUndo(scene, t.tool, t.objects)
    expect(gizmoBox(t.preview).max.x).toBeCloseTo(1, 6)
  })

  // C23
  it('New or Open ends a drag in progress', () => {
    const scene = makeRig('parallel', makeCamera('parallel', [0, 0, 50], [0, 1, 0])).scene
    const box = makeBox(scene, 0, 0, 1, 1, 0.5)
    const t = make(scene, [obj(box)])
    const grip: V3 = [1, 0.5, 0.25]
    t.tool.onPointerDown(snapAt(grip), rayAt(grip))
    // The host's document reset (Viewport.notifyLoaded), then the cleared
    // selection.
    ;(t.tool as unknown as { onDocumentReset?: () => void }).onDocumentReset?.()
    t.tool.setSelection([])
    expect(t.tool.capturingInput()).toBe(false)
  })
})

describe('ScaleTool audit: deleting and small sizes', () => {
  function grabbed(grip: V3) {
    const scene = makeRig('parallel', makeCamera('parallel', [0, 0, 50], [0, 1, 0])).scene
    const box = makeBox(scene, 0, 0, 1, 1, 0.5)
    const t = make(scene, [obj(box)])
    t.tool.onPointerDown(snapAt(grip), rayAt(grip))
    expect(t.tool.capturingInput()).toBe(true)
    return { ...t, scene, box }
  }

  it('deleting what is being dragged ends the drag', () => {
    const t = grabbed([1, 0.5, 0.25])
    t.scene.delete_selection(new Uint8Array([0]), new BigUint64Array([t.box]))
    render(t.scene, t.objects)
    t.tool.setSelection([])
    expect(t.tool.capturingInput()).toBe(false)
  })

  it('selecting something else leaves the drag of a live object alone', () => {
    const t = grabbed([1, 0.5, 0.25])
    t.tool.setSelection([])
    expect(t.tool.capturingInput()).toBe(true)
  })

  it('a typed factor too small for the kernel still scales, without a refusal', () => {
    const t = grabbed([1, 1, 0.5])
    typeText(t.tool, '0.00002')
    enter(t.tool)
    expect(t.toasts).toEqual([])
    const b = bounds(t.scene, t.box)
    expect(b[3] - b[0]).toBeLessThan(0.0002)
    expect(b[3] - b[0]).toBeGreaterThan(0)
  })

  it('a typed size never goes under 0.01 mm', () => {
    const t = grabbed([1, 0.5, 0.25])
    typeText(t.tool, '0.0000001')
    enter(t.tool)
    const b = bounds(t.scene, t.box)
    expect(b[3] - b[0]).toBeCloseTo(1e-5, 9)
  })
})

describe('ScaleTool audit: parallel views', () => {
  function inView(eye: V3, up: V3, camTarget: V3 = [0, 0, 0]) {
    const rig = makeRig('parallel', makeCamera('parallel', eye, up, camTarget))
    const box = makeBox(rig.scene, 0, 0, 1, 1, 0.5)
    const t = make(rig.scene, [obj(box)])
    t.tool.updateGripScale(rig.cam, () => 0.01)
    const move = (w: V3) => {
      const { snap, ray } = rig.resolveAt(t.tool as Tool, w)
      t.tool.onPointerMove(snap, ray)
    }
    const down = (w: V3) => {
      const { snap, ray } = rig.resolveAt(t.tool as Tool, w)
      t.tool.onPointerDown(snap, ray)
    }
    return { ...t, rig, box, move, down }
  }

  // C3
  it('the right-middle handle stretches the width in a Front view', () => {
    const r = inView([0, -50, 0], [0, 0, 1])
    r.down([1, 0, 0.25])
    expect(r.tool.capturingInput()).toBe(true)
    r.move([2, 0, 0.25])
    r.down([2, 0, 0.25])
    expect(bounds(r.rig.scene, r.box)[3]).toBeCloseTo(2, 2)
  })

  it('a corner handle scales evenly in a Front view, where nothing lies under the cursor', () => {
    const r = inView([0, -50, 0], [0, 0, 1])
    r.down([1, 0, 0.5])
    expect(r.tool.capturingInput()).toBe(true)
    r.move([2, 0, 1])
    r.down([2, 0, 1])
    const b = bounds(r.rig.scene, r.box)
    expect(b[3] - b[0]).toBeGreaterThan(1.4)
    expect((b[3] - b[0]) / (b[5] - b[2])).toBeCloseTo(2, 6)
  })

  // C7
  it('the right-middle handle leaves the height alone in a Top view', () => {
    // The app's Top view is tilted by POLE_TILT (0.001 rad).
    const r = inView([0, -0.05, 50], [0, 1, 0])
    r.down([1, 0.5, 0.5])
    expect(r.tool.capturingInput()).toBe(true)
    // One pixel of wobble across the drag.
    r.move([2, 0.51, 0.5])
    r.down([2, 0.51, 0.5])
    const b = bounds(r.rig.scene, r.box)
    expect(b[3]).toBeCloseTo(2, 2)
    expect(b[5] - b[2]).toBeCloseTo(0.5, 6)
  })
})

describe('ScaleTool audit: locks', () => {
  function lockedPair() {
    const scene = makeRig('parallel', makeCamera('parallel', [0, 0, 50], [0, 1, 0])).scene
    const a = makeBox(scene, 0, 0, 1, 1, 0.5)
    const b = makeBox(scene, 3, 0, 4, 1, 0.5)
    scene.set_nodes_locked(new Uint8Array([0]), new BigUint64Array([b]), true)
    return { scene, a, b }
  }

  // C9
  it('a typed size measures only what will change when a locked item is left behind', () => {
    const { scene, a, b } = lockedPair()
    const t = make(scene, [obj(a), obj(b)])
    const box = gizmoBox(t.preview)
    const grip: V3 = [box.max.x, 0.5, 0.25]
    t.tool.onPointerDown(snapAt(grip), rayAt(grip))
    typeText(t.tool, '2m')
    enter(t.tool)
    const after = bounds(scene, a)
    expect(after[3] - after[0]).toBeCloseTo(2, 6)
  })

  it('hovering a handle of a locked object says it is locked before the click', () => {
    const { scene, b } = lockedPair()
    const t = make(scene, [obj(b)])
    t.tool.onPointerMove(null, rayAt([4, 0.5, 0.25]))
    expect((t.tool as Tool).hoverHint?.() ?? '').toContain('Locked')
  })
})

describe('ScaleTool audit: drawn shapes', () => {
  // C17 C19
  it('typing again after a scale that changed nothing undoes no earlier step', () => {
    const scene = makeRig('parallel', makeCamera('parallel', [0, 0, 50], [0, 1, 0])).scene
    const other = makeBox(scene, 5, 5, 6, 6, 1)
    const ground = ctxOfPlane([0, 0, 0], [0, 0, 1]) as string
    const d = scene.draft_begin_ctx(ground, 'Line')
    const pts: V3[] = [[0, 0, 0], [2, 0, 0], [2, 1, 0], [0, 1, 0]]
    pts.forEach((p, i) => {
      const q = pts[(i + 1) % 4]
      scene.draft_add_segment(d, p[0], p[1], p[2], q[0], q[1], q[2]).free()
    })
    scene.draft_end(d)
    // The unrelated later step.
    scene.transform_selection(new Uint8Array([0]), new BigUint64Array([other]), new BigUint64Array(0), shiftX(3))
    invalidatePlaneUnits()
    const unit = readPlaneUnits(scene as unknown as WasmScene, ground)!.units[0]
    const t = make(scene, [draftRef('draft-island', ground, unit.key)])
    // About the center, -1 along red maps the rectangle onto itself.
    t.tool.toggleCenterAnchor()
    const grip: V3 = [2, 0.5, 0]
    t.tool.onPointerDown(snapAt(grip), rayAt(grip))
    expect(t.tool.capturingInput()).toBe(true)
    const depth = scene.undo_depth()
    typeText(t.tool, '-1')
    enter(t.tool)
    expect(scene.undo_depth()).toBe(depth)
    typeText(t.tool, '3')
    enter(t.tool)
    expect(bounds(scene, other)[0]).toBeCloseTo(8, 6)
  })

  // C2: the handles stand in the face's own directions, so none leaves it.
  it('a shape drawn on a sloped face scales along its face', () => {
    const scene = makeRig('parallel', makeCamera('parallel', [0, 0, 50], [0, 1, 0])).scene
    const box = makeBox(scene, 0, 0, 4, 4, 1)
    const c = Math.SQRT1_2
    // Tip the box 45 degrees about red: its top now slopes.
    scene.transform_selection(
      new Uint8Array([0]), new BigUint64Array([box]), new BigUint64Array(0),
      new Float64Array([1, 0, 0, 0, 0, c, -c, 0, 0, c, c, 0]),
    )
    const at = (x: number, y: number): V3 => [x, c * (y - 1), c * (y + 1)]
    const ctx = ctxOfPlane(at(0, 0), [0, -c, c]) as string
    const d = scene.draft_begin_ctx(ctx, 'Rectangle')
    const pts = [at(1, 1), at(2, 1), at(2, 2), at(1, 2)]
    pts.forEach((p, i) => {
      const q = pts[(i + 1) % 4]
      scene.draft_add_segment(d, p[0], p[1], p[2], q[0], q[1], q[2]).free()
    })
    scene.draft_end(d)
    invalidatePlaneUnits()
    const units = readPlaneUnits(scene as unknown as WasmScene, ctx)!.units
    const unit = units.find((u) => u.edges.every((e) => e.a[0] > 0.5 && e.a[0] < 2.5))!
    const t = make(scene, [draftRef('draft-island', ctx, unit.key)])
    // The handles, by where they stand: every one is on the face's plane.
    const gizmo = t.preview.getObjectByName('ScaleGizmo') as THREE.Group
    const grips = gizmo.children.filter((o): o is THREE.Mesh => o instanceof THREE.Mesh).map((m) => m.position)
    expect(grips.length).toBeGreaterThan(0)
    for (const p of grips) expect(p.z - p.y).toBeCloseTo(at(0, 0)[2] - at(0, 0)[1], 9)
    // The up-slope face handle, and a point half a shape further up the slope.
    const grip = at(1.5, 2)
    t.tool.onPointerDown(snapAt(grip), rayAt(grip))
    expect(t.tool.capturingInput()).toBe(true)
    const off = at(1.5, 2.5)
    t.tool.onPointerMove(snapAt(off), rayAt(off))
    expect(t.tool.blockedReason()).toBeNull()
    t.tool.onPointerDown(snapAt(off), rayAt(off))
    expect(t.toasts).toEqual([])
    const after = readPlaneUnits(scene as unknown as WasmScene, ctx)!.units.find((u) => u.edges.every((e) => e.a[0] > 0.5 && e.a[0] < 2.5))!
    const ys = after.edges.map((e) => e.a[1])
    expect(Math.max(...ys)).toBeCloseTo(at(1, 2.5)[1], 9)
    expect(Math.min(...ys)).toBeCloseTo(at(1, 1)[1], 9)
  })
})

describe('ScaleTool audit: components', () => {
  // C14
  it('the box of a component includes the lines drawn inside it', () => {
    const scene = makeRig('parallel', makeCamera('parallel', [0, 0, 50], [0, 1, 0])).scene
    const box = makeBox(scene, 0, 0, 1, 1, 1)
    scene.make_component(new Uint8Array([0]), new BigUint64Array([box]))
    const [inst] = [...scene.instance_ids()]
    const ctx = ctxOfPlane([0, 0, 0], [0, 0, 1], inst) as string
    const d = scene.draft_begin_ctx(ctx, 'Line')
    scene.draft_add_segment(d, 3, 0, 0, 3, 1, 0).free()
    scene.draft_end(d)
    invalidatePlaneUnits()
    // The rendered placement holds the member meshes only.
    const group = new THREE.Group()
    const mesh = new THREE.Mesh(new THREE.BoxGeometry(1, 1, 1))
    mesh.position.set(0.5, 0.5, 0.5)
    group.add(mesh)
    group.updateMatrixWorld(true)
    const t = make(scene, [{ kind: 'instance', id: inst }], () => group)
    expect(Array.from(scene.instance_sketch_bounds(inst) ?? [])[3]).toBeCloseTo(3, 6)
    expect(gizmoBox(t.preview).max.x).toBeCloseTo(3, 6)
  })
})
