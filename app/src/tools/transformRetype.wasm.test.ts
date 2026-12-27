/**
 * The typed value after a Move, Rotate or Scale commit, and the Locked line,
 * against the real compiled wasm kernel.
 */

import { beforeAll, describe, expect, it } from 'vitest'
import * as THREE from 'three'
import { MoveTool } from './MoveTool'
import { RotateTool } from './RotateTool'
import { ScaleTool } from './ScaleTool'
import { FlipTool } from './FlipTool'
import { initKernel, makeBox } from './endOnScaleTape.kit'
import { Scene } from '../wasm/pkg/wasm_api.js'
import { cueColors } from './FollowMeTool'
import type { NodeRef } from '../panels/treeModel'
import type { Scene as WasmScene } from '../wasm/loader'
import type { Ray } from '../viewport/math'
import type { BlockedEntry, Snap } from './types'

beforeAll(initKernel)

const obj = (id: bigint): NodeRef => ({ kind: 'object', id })
const down = (x: number, y: number): Ray => ({ origin: [x, y, 50], direction: [0, 0, -1] })
const snap = (x: number, y: number, z = 0): Snap => ({ x, y, z, kind: 'endpoint' })
const key = (k: string): KeyboardEvent =>
  ({ key: k, repeat: false, preventDefault: () => { /* no-op */ } }) as unknown as KeyboardEvent
type Keyed = { onKey(ev: KeyboardEvent): void }
const type = (tool: Keyed, text: string): void => {
  for (const ch of text) tool.onKey(key(ch))
}
const enter = (tool: Keyed): void => tool.onKey(key('Enter'))
const bounds = (scene: Scene, id: bigint) => Array.from(scene.object_bounds(id, undefined))
const ids = (scene: Scene) => Array.from(scene.object_ids())

/** Two unit boxes, far apart. */
function twoBoxes() {
  const scene = new Scene()
  const a = makeBox(scene, 0, 0, 1, 1, 1)
  const b = makeBox(scene, 10, 0, 11, 1, 1)
  return { scene, a, b }
}

interface Host {
  selected: NodeRef[][]
  readouts: { text: string; blocked: string | null }[]
  toasts: string[]
}

function host(): Host {
  return { selected: [], readouts: [], toasts: [] }
}

function moveTool(scene: Scene, h: Host, selection: NodeRef[]): MoveTool {
  const tool: MoveTool = new MoveTool(
    scene as unknown as WasmScene, new THREE.Group(), null, selection,
    (nodes) => { h.selected.push(nodes); tool.setSelection(nodes) },
    (m) => h.toasts.push(m),
    (text: string, o?: { blocked?: BlockedEntry }) => h.readouts.push({ text, blocked: o?.blocked?.code ?? null }),
  )
  return tool
}

function drag(tool: MoveTool, dx: number): void {
  tool.onPointerDown(snap(0, 0), down(0, 0))
  tool.onPointerMove(snap(dx, 0), down(dx, 0))
  tool.onPointerDown(snap(dx, 0), down(dx, 0))
}

function rotateTool(scene: Scene, h: Host, selection: NodeRef[]): RotateTool {
  const tool: RotateTool = new RotateTool(
    scene as unknown as WasmScene, new THREE.Group(), null, selection,
    (nodes) => { h.selected.push(nodes); tool.setSelection(nodes) },
    (m) => h.toasts.push(m),
  )
  return tool
}

function spin(tool: RotateTool): void {
  tool.onPointerDown(snap(0, 0), down(0, 0))
  tool.onPointerDown(snap(2, 0), down(2, 0))
  tool.onPointerMove(snap(0, 2), down(0, 2))
  tool.onPointerDown(snap(0, 2), down(0, 2))
}

describe('typing 0 after a move or rotate takes it back', () => {
  it('a move', () => {
    const { scene, a } = twoBoxes()
    const h = host()
    const tool = moveTool(scene, h, [obj(a)])
    const depth = scene.undo_depth()
    drag(tool, 4)
    type(tool, '0')
    enter(tool)
    expect(bounds(scene, a)[0]).toBeCloseTo(0, 9)
    expect(scene.undo_depth()).toBe(depth)
    expect(h.selected.at(-1)).toEqual([obj(a)])
  })

  it('a copy, and its array, leaving no copies', () => {
    const { scene, a } = twoBoxes()
    const h = host()
    const tool = moveTool(scene, h, [obj(a)])
    const depth = scene.undo_depth()
    tool.toggleCopyMode()
    tool.toggleCopyMode() // an independent copy
    drag(tool, 3)
    expect(h.toasts).toEqual([])
    expect(ids(scene)).toHaveLength(3)
    type(tool, '3x')
    enter(tool)
    expect(ids(scene)).toHaveLength(5)
    type(tool, '0')
    enter(tool)
    expect(ids(scene)).toHaveLength(2)
    expect(scene.undo_depth()).toBe(depth)
    expect(h.selected.at(-1)).toEqual([obj(a)])
    expect(tool.capturesKey('x')).toBe(false)
    expect(tool.capturingInput()).toBe(false)
  })

  it('a rotation', () => {
    const { scene, a } = twoBoxes()
    const h = host()
    const tool = rotateTool(scene, h, [obj(a)])
    const depth = scene.undo_depth()
    spin(tool)
    expect(scene.undo_depth()).toBe(depth + 1)
    type(tool, '0')
    enter(tool)
    expect(scene.undo_depth()).toBe(depth)
    expect(bounds(scene, a)[0]).toBeCloseTo(0, 9)
  })
})

describe('a copy tap changes what the typed value does', () => {
  it('a plain move becomes a copy', () => {
    const { scene, a } = twoBoxes()
    const h = host()
    const tool = moveTool(scene, h, [obj(a)])
    drag(tool, 4)
    tool.toggleCopyMode()
    tool.toggleCopyMode() // an independent copy
    type(tool, '3')
    expect(h.readouts.at(-1)!.text).toContain('Independent copy')
    enter(tool)
    expect(ids(scene)).toHaveLength(3)
    expect(bounds(scene, a)[0]).toBeCloseTo(0, 9)
    const copy = ids(scene).find((i) => i !== a && bounds(scene, i)[0] < 9)!
    expect(bounds(scene, copy)[0]).toBeCloseTo(3, 9)
  })

  it('a copy becomes a plain move', () => {
    const { scene, a } = twoBoxes()
    const h = host()
    const tool = moveTool(scene, h, [obj(a)])
    tool.toggleCopyMode()
    tool.toggleCopyMode() // an independent copy
    drag(tool, 4)
    expect(ids(scene)).toHaveLength(3)
    tool.toggleCopyMode() // move
    type(tool, '3')
    enter(tool)
    expect(ids(scene)).toHaveLength(2)
    expect(bounds(scene, a)[0]).toBeCloseTo(3, 9)
    expect(tool.capturesKey('x')).toBe(false)
  })

  it('a plain rotation becomes a copy', () => {
    const { scene, a } = twoBoxes()
    const h = host()
    const tool = rotateTool(scene, h, [obj(a)])
    spin(tool)
    tool.toggleCopyMode()
    tool.toggleCopyMode() // an independent copy
    type(tool, '45')
    enter(tool)
    expect(ids(scene)).toHaveLength(3)
    expect(bounds(scene, a)[0]).toBeCloseTo(0, 9)
  })
})

describe('typed values stop once something else is selected', () => {
  it('Move', () => {
    const { scene, a, b } = twoBoxes()
    const h = host()
    const tool = moveTool(scene, h, [obj(a)])
    drag(tool, 4)
    tool.setSelection([obj(b)])
    expect(tool.statusHint()).not.toContain('redo')
    type(tool, '3')
    expect(h.readouts.at(-1)!.blocked).toBe('RetypeEnded')
    enter(tool)
    expect(bounds(scene, a)[0]).toBeCloseTo(4, 9)
  })

  it('Rotate', () => {
    const { scene, a, b } = twoBoxes()
    const h = host()
    const tool = rotateTool(scene, h, [obj(a)])
    spin(tool)
    const after = bounds(scene, a)
    tool.setSelection([obj(b)])
    type(tool, '3')
    enter(tool)
    expect(bounds(scene, a)).toEqual(after)
  })

  it('Scale', () => {
    const { scene, a, b } = twoBoxes()
    const h = host()
    const tool = scaleTool(scene, h, [obj(a)])
    const depth = scene.undo_depth()
    scaleTop(tool, 2)
    const after = bounds(scene, a)
    tool.setSelection([obj(b)])
    type(tool, '3')
    enter(tool)
    expect(bounds(scene, a)).toEqual(after)
    expect(scene.undo_depth()).toBe(depth + 1)
  })

  it('the same selection again keeps the window', () => {
    const { scene, a } = twoBoxes()
    const h = host()
    const tool = moveTool(scene, h, [obj(a)])
    drag(tool, 4)
    tool.setSelection([obj(a)])
    type(tool, '3')
    enter(tool)
    expect(bounds(scene, a)[0]).toBeCloseTo(3, 9)
  })
})

/** Meshes standing in for SceneRenderer's, which Scale measures. */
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

function scaleTool(scene: Scene, h: Host, selection: NodeRef[]): ScaleTool {
  const objects = new THREE.Group()
  render(scene, objects)
  const tool: ScaleTool = new ScaleTool(
    scene as unknown as WasmScene, new THREE.Group(), objects, selection,
    (nodes) => { render(scene, objects); h.selected.push(nodes); tool.setSelection(nodes) },
    (m) => h.toasts.push(m),
  )
  tool.activate()
  return tool
}

/** Drag the +Z face grip of the unit box at the origin up to `z`. */
function scaleTop(tool: ScaleTool, z: number): void {
  tool.onPointerDown(snap(0.5, 0.5, 1), down(0.5, 0.5))
  tool.onPointerMove(snap(0.5, 0.5, z), down(0.5, 0.5))
  tool.onPointerDown(snap(0.5, 0.5, z), down(0.5, 0.5))
}

describe('typing 1 after a scale keeps taking values, from the original size', () => {
  it('2, then 1, then 3', () => {
    const { scene, a } = twoBoxes()
    const h = host()
    const tool = scaleTool(scene, h, [obj(a)])
    const depth = scene.undo_depth()
    scaleTop(tool, 2)
    expect(bounds(scene, a)[5]).toBeCloseTo(2, 9)
    type(tool, '1')
    enter(tool)
    expect(bounds(scene, a)[5]).toBeCloseTo(1, 9)
    expect(scene.undo_depth()).toBe(depth)
    type(tool, '1')
    enter(tool)
    expect(scene.undo_depth()).toBe(depth)
    type(tool, '3')
    enter(tool)
    expect(bounds(scene, a)[5]).toBeCloseTo(3, 9)
    expect(scene.undo_depth()).toBe(depth + 1)
  })
})

describe('the Locked line beside the cursor', () => {
  function locked() {
    const made = twoBoxes()
    made.scene.set_nodes_locked(new Uint8Array([0]), new BigUint64Array([made.a]), true)
    return made
  }

  it('Move and Rotate, with a locked selection', () => {
    const { scene, a, b } = locked()
    expect(moveTool(scene, host(), [obj(a)]).hoverHint()).toBe('Locked')
    expect(rotateTool(scene, host(), [obj(a)]).hoverHint()).toBe('Locked')
    expect(moveTool(scene, host(), [obj(a), obj(b)]).hoverHint()).toBeNull()
    // A copy of a locked thing is allowed.
    const copying = moveTool(scene, host(), [obj(a)])
    copying.toggleCopyMode()
    expect(copying.hoverHint()).toBeNull()
  })

  it('Scale, over a handle', () => {
    const { scene, a } = locked()
    const h = host()
    const tool = scaleTool(scene, h, [obj(a)])
    expect(tool.hoverHint()).toBeNull()
    tool.onPointerMove(snap(0.5, 0.5, 1), down(0.5, 0.5))
    expect(tool.hoverHint()).toBe('Locked')
    tool.onPointerDown(snap(0.5, 0.5, 1), down(0.5, 0.5))
    expect(h.toasts).toEqual(['Locked'])
  })

  it('Flip, over a plane', () => {
    const { scene, a } = locked()
    const toasts: string[] = []
    const objects = new THREE.Group()
    render(scene, objects)
    const tool = new FlipTool(
      scene as unknown as WasmScene, new THREE.Group(), objects, [obj(a)], () => { /* no-op */ }, (m) => toasts.push(m),
    )
    tool.activate()
    expect(tool.hoverHint()).toBeNull()
    const through: Ray = { origin: [5, 0.6, 0.6], direction: [-1, 0, 0] }
    tool.onPointerMove(null, through)
    expect(tool.hoveredPlane()).not.toBeNull()
    expect(tool.hoverHint()).toBe('Locked')
    tool.toggleCopyMode()
    expect(tool.hoverHint()).toBeNull()
  })
})

describe('Rotate: a start point on the rotation axis', () => {
  it('is shown blocked before the click, and the click waits', () => {
    const { scene, a } = twoBoxes()
    const preview = new THREE.Group()
    const tool = new RotateTool(
      scene as unknown as WasmScene, preview, null, [obj(a)], () => { /* no-op */ }, () => { /* no-op */ },
    )
    tool.onPointerDown(snap(0, 0), down(0, 0))
    const line = () => preview.children.find((c) => c instanceof THREE.LineSegments) as THREE.LineSegments
    const color = () => (line().material as THREE.LineDashedMaterial).color.getHex()
    tool.onPointerMove(snap(0, 0, 2), down(0, 0))
    expect(tool.hoverHint()).toBe('Pick a point off the rotation axis.')
    expect(tool.statusHint()).toBe('Pick a point off the rotation axis.')
    expect(color()).toBe(cueColors().blocked)
    tool.onPointerDown(snap(0, 0, 2), down(0, 0))
    expect(tool.gestureInFlight()).toBe(true)
    tool.onPointerMove(snap(2, 0), down(2, 0))
    expect(tool.hoverHint()).toBeNull()
    expect(color()).not.toBe(cueColors().blocked)
  })
})

describe('the window stays open after a typed 0', () => {
  it('a following distance lays the move again, from where it started', () => {
    const { scene, a } = twoBoxes()
    const h = host()
    const tool = moveTool(scene, h, [obj(a)])
    const depth = scene.undo_depth()
    drag(tool, 4)
    type(tool, '0')
    enter(tool)
    expect(tool.capturesKey('1')).toBe(true)
    // A second 0 changes nothing.
    type(tool, '0')
    enter(tool)
    expect(scene.undo_depth()).toBe(depth)
    type(tool, '3')
    enter(tool)
    expect(bounds(scene, a)[0]).toBeCloseTo(3, 9)
    expect(scene.undo_depth()).toBe(depth + 1)
  })

  it('a following distance makes the copy again', () => {
    const { scene, a } = twoBoxes()
    const h = host()
    const tool = moveTool(scene, h, [obj(a)])
    tool.toggleCopyMode()
    tool.toggleCopyMode() // an independent copy
    drag(tool, 4)
    type(tool, '0')
    enter(tool)
    expect(ids(scene)).toHaveLength(2)
    type(tool, '3')
    enter(tool)
    expect(ids(scene)).toHaveLength(3)
    expect(bounds(scene, a)[0]).toBeCloseTo(0, 9)
    const copy = ids(scene).find((i) => i !== a && bounds(scene, i)[0] < 9)!
    expect(bounds(scene, copy)[0]).toBeCloseTo(3, 9)
  })

  it('a following angle rotates again', () => {
    const { scene, a } = twoBoxes()
    const h = host()
    const tool = rotateTool(scene, h, [obj(a)])
    const depth = scene.undo_depth()
    spin(tool)
    const turned = bounds(scene, a)
    type(tool, '0')
    enter(tool)
    expect(tool.capturesKey('4')).toBe(true)
    type(tool, '0')
    enter(tool)
    expect(scene.undo_depth()).toBe(depth)
    type(tool, '90')
    enter(tool)
    expect(scene.undo_depth()).toBe(depth + 1)
    bounds(scene, a).forEach((v, i) => expect(v).toBeCloseTo(turned[i], 9))
  })
})

describe('a decimal comma is not a grid', () => {
  it('leaves the arrow keys alone', () => {
    const { scene, a } = twoBoxes()
    const h = host()
    const tool = moveTool(scene, h, [obj(a)])
    tool.toggleCopyMode()
    tool.toggleCopyMode()
    drag(tool, 4)
    type(tool, '2,5')
    expect(tool.capturesKey('ArrowLeft')).toBe(false)
    for (let i = 0; i < 3; i++) tool.onKey(key('Backspace'))
    type(tool, '4x,')
    expect(tool.capturesKey('ArrowLeft')).toBe(true)
  })
})
