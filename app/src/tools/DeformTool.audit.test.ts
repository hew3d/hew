/**
 * Audit reproductions for DeformTool: each test states what a person should
 * see and fails while the defect is present.
 */
import { describe, it, expect, vi } from 'vitest'
import * as THREE from 'three'
import { DeformTool } from './DeformTool'
import { toolHasArmedGesture } from './types'
import type { Scene as WasmScene } from '../wasm/loader'
import type { Ray } from '../viewport/math'
import type { NodeRef } from '../panels/treeModel'
import type { DeformMode } from './deformMode'

const OBJECT = 5n
const OTHER = 6n
const selection: NodeRef[] = [{ kind: 'object', id: OBJECT }]

const meshStub = () => ({
  positions: () => new Float32Array([0, 0, 0, 1, 0, 0, 0, 1, 0]),
  normals: () => new Float32Array([0, 0, 1, 0, 0, 1, 0, 0, 1]),
  indices: () => new Uint32Array([0, 1, 2]),
  edge_positions: () => new Float32Array([0, 0, 0, 1, 0, 0]),
  free: vi.fn(),
})

/** Two 0.1 x 0.1 x 1 bars standing on the ground, as the renderer names them. */
function objectsGroup(): THREE.Group {
  const root = new THREE.Group()
  for (const [id, x] of [[OBJECT, 0], [OTHER, 3]] as const) {
    const g = new THREE.Group()
    g.name = `Object_${id}`
    const mesh = new THREE.Mesh(new THREE.BoxGeometry(0.1, 0.1, 1), new THREE.MeshBasicMaterial())
    mesh.position.set(x, 0, 0.5)
    g.add(mesh)
    root.add(g)
  }
  root.updateMatrixWorld(true)
  return root
}

const key = (k: string): KeyboardEvent => ({ key: k, ctrlKey: false, metaKey: false }) as KeyboardEvent
function typeIn(tool: DeformTool, text: string): void {
  for (const c of text) tool.onKey(key(c))
  tool.onKey(key('Enter'))
}
const down = (x: number, y: number): Ray => ({ origin: [x, y, 5], direction: [0, 0, -1] })
/** A parallel-view ray through `p` along `dir`. */
function through(p: [number, number, number], dir: [number, number, number]): Ray {
  const n = Math.hypot(...dir)
  const d: [number, number, number] = [dir[0] / n, dir[1] / n, dir[2] / n]
  return { origin: [p[0] - 5 * d[0], p[1] - 5 * d[1], p[2] - 5 * d[2]], direction: d }
}

function setup(mode: DeformMode, over: Record<string, unknown> = {}, sel: NodeRef[] = selection) {
  let gen = 1n
  const scene = {
    deform_preview: vi.fn((_o: bigint, _s: string) => meshStub()),
    deform: vi.fn((_o: bigint, _s: string) => { gen += 1n; return { free: vi.fn() } }),
    deform_limit: vi.fn(() => 1),
    deform_preview_limit: vi.fn(() => 1),
    history_generation: vi.fn(() => gen),
    scene_undo: vi.fn(() => { gen += 1n; return { free: vi.fn() } }),
    scene_redo: vi.fn(() => { gen += 1n; return { free: vi.fn() } }),
    pick_face: vi.fn(),
    pick_sketch_edge: vi.fn(),
    sketch_edge_endpoints: vi.fn(),
    ...over,
  }
  const group = objectsGroup()
  const onCommit = vi.fn()
  const onToast = vi.fn()
  const onMeasurement = vi.fn()
  const tool = new DeformTool(
    scene as unknown as WasmScene, new THREE.Group(), group, sel, onCommit, onToast, onMeasurement, mode,
  )
  return { scene, tool, group, onCommit, onToast, onMeasurement }
}
type T = ReturnType<typeof setup>

/** Press on the top face of the bar, off the axis. */
function grabTop(t: T, x = 0.04, y = 0) {
  t.tool.onPointerMove(null, down(x, y))
  t.tool.onPointerDown(null, down(x, y))
}
/** A committed 90° twist, window open. */
function twisted(): T {
  const t = setup('twist')
  grabTop(t)
  typeIn(t.tool, '90')
  expect(t.scene.deform).toHaveBeenCalledTimes(1)
  return t
}
const spec = (t: T) => JSON.parse(t.scene.deform.mock.calls.at(-1)![1])

/** A drawn L of two edges for Bend to Path. */
function pathScene() {
  return {
    pick_sketch_edge: vi.fn(() => ({ sketch: () => 9n, edge: () => 1n, free: vi.fn() })),
    sketch_edge_island: vi.fn(() => 5n),
    sketch_island_edges: vi.fn(() => new BigUint64Array([1n, 2n])),
    sketch_edge_endpoints: vi.fn((_s: bigint, e: bigint) =>
      e === 1n ? new Float64Array([0, 0, 0, 1, 0, 0]) : new Float64Array([1, 0, 0, 1, 1, 0])),
  }
}

describe('DeformTool audit — the retype window', () => {
  // F1
  it('selecting another solid stops a typed value from redoing the previous solid', () => {
    const t = twisted()
    t.tool.setSelection([{ kind: 'object', id: OTHER }])
    typeIn(t.tool, '45')
    expect(t.scene.scene_undo).not.toHaveBeenCalled()
  })

  // F1
  it('changing the Deform mode stops a typed value from redoing the previous mode', () => {
    const t = twisted()
    t.tool.setMode('taper')
    typeIn(t.tool, '60%')
    expect(t.scene.scene_undo).not.toHaveBeenCalled()
    expect(t.onToast).not.toHaveBeenCalled()
  })

  // F17
  it('retyping a no-change amount takes the deform back without recording an empty step', () => {
    const t = twisted()
    typeIn(t.tool, '0')
    expect(t.scene.scene_undo).toHaveBeenCalledTimes(1)
    expect(t.scene.deform).toHaveBeenCalledTimes(1)
  })
})

/** The host's undo: the mesh is back to a 0.5 m bar, then the tool is told. */
function undoToShorterBar(t: T) {
  const mesh = t.group.getObjectByName(`Object_${OBJECT}`)!.children[0]
  mesh.scale.set(1, 1, 0.5)
  mesh.position.set(0, 0, 0.25)
  t.group.updateMatrixWorld(true)
  t.tool.endRetype()
  t.tool.onHistoryChanged()
}

describe('DeformTool audit — undo and delete under the tool', () => {
  // F2
  it('the next drag after an undo uses the box of the restored solid', () => {
    const t = twisted()
    undoToShorterBar(t)
    grabTop(t)
    typeIn(t.tool, '30')
    expect(spec(t).frame.length).toBeCloseTo(0.5, 6)
  })

  // F2
  it('a click after an undo in mid-drag never commits the pre-undo box', () => {
    const t = setup('twist')
    grabTop(t)
    t.tool.onPointerMove(null, down(0, 0.04))
    undoToShorterBar(t)
    t.tool.onPointerDown(null, down(0, 0.04))
    for (const call of t.scene.deform.mock.calls) expect(JSON.parse(call[1]).frame.length).toBeCloseTo(0.5, 6)
  })

  it('after an undo that leaves the box alone, the drag goes on and commits what it previews', () => {
    const t = setup('twist')
    grabTop(t, 0.04, 0)
    t.tool.onPointerMove(null, down(0, 0.04))
    t.tool.onHistoryChanged()
    t.tool.onPointerMove(null, down(-0.04, 0))
    const previews = vi.mocked(t.scene.deform_preview).mock.calls
    const shown = previews[previews.length - 1]
    t.tool.onPointerDown(null, down(-0.04, 0))
    expect(t.scene.deform).toHaveBeenCalledTimes(1)
    expect(t.scene.deform.mock.calls[0].slice(0, 2)).toEqual(shown.slice(0, 2))
  })

  // F4
  it.each(['twist', 'bend-to-path'] as const)('deleting the solid in mid-gesture ends the gesture (%s)', (mode) => {
    const t = setup(mode, pathScene())
    if (mode === 'twist') grabTop(t)
    else t.tool.onPointerDown({ x: 0, y: 0, z: 0, kind: 'endpoint' }, down(0, 0))
    // Delete stays the app's: it deletes the solid and clears the selection.
    expect(t.tool.capturesKey('Delete')).toBe(false)
    t.group.remove(t.group.getObjectByName(`Object_${OBJECT}`)!)
    t.tool.setSelection([])
    t.tool.onDocumentChanged()
    expect(toolHasArmedGesture(t.tool)).toBe(false)
  })

  // F15
  it('Bend to Path follows a new selection made while picking the base line', () => {
    const t = setup('bend-to-path', pathScene())
    t.tool.setSelection([{ kind: 'object', id: OTHER }])
    t.tool.onPointerDown({ x: 0, y: 0, z: 0, kind: 'endpoint' }, down(0, 0))
    t.tool.onPointerDown({ x: 0, y: 0, z: 1, kind: 'endpoint' }, down(0, 0))
    t.tool.onPointerDown(null, down(0.5, 0))
    t.tool.onKey(key('Enter'))
    expect(t.scene.deform.mock.calls[0][0]).toBe(OTHER)
  })
})

describe('DeformTool audit — typed amounts', () => {
  /** Toasted, or the measurement box shows a blocked reason. */
  const saidWhy = (t: T) =>
    t.onToast.mock.calls.length > 0 || t.onMeasurement.mock.calls.some((c) => c[1]?.blocked !== undefined)

  // F5: held, a new blocked state needs a ledger row and the maintainer.
  it.fails('an unusable typed amount says why on Enter', () => {
    const cases: [DeformMode, string][] = [
      ['twist', '0'], ['bend', '0'], ['taper', '0'], ['taper', '0%'], ['taper', '-5'],
      ['twist', '25m'], ['twist', '3/4'], ['twist', '.'],
    ]
    for (const [mode, text] of cases) {
      const t = setup(mode)
      grabTop(t)
      typeIn(t.tool, text)
      expect.soft(saidWhy(t), `${mode} drag "${text}"`).toBe(true)
    }
    const t = twisted()
    typeIn(t.tool, '3/4')
    expect.soft(saidWhy(t), 'twist retype "3/4"').toBe(true)
  })

  // F12: held, how a comma reads is a decision for every tool.
  it.fails('a decimal comma is never read as a ten times larger number', () => {
    const t = setup('twist')
    grabTop(t)
    typeIn(t.tool, '2,5')
    if (t.scene.deform.mock.calls.length > 0) expect(spec(t).angle).toBeCloseTo((2.5 * Math.PI) / 180, 9)
    else expect(saidWhy(t)).toBe(true)
  })

  // F16
  it('a refused station count is not reported as set', () => {
    const t = setup('twist', {
      deform_preview: vi.fn((_o: bigint, s: string) => {
        if ((JSON.parse(s).stations ?? 0) > 4096) throw new Error('AmountOutOfRange: too many stations')
        return meshStub()
      }),
    })
    grabTop(t)
    t.tool.onPointerMove(null, down(0, 0.04))
    typeIn(t.tool, '5000s')
    expect(t.tool.statusHint()).not.toContain('Stations set to 5000')
  })

  // F20
  it('Enter on a typed zero does not leave the old amount for the next click to commit', () => {
    const t = setup('twist')
    grabTop(t)
    t.tool.onPointerMove(null, down(0, 0.04))
    typeIn(t.tool, '0')
    t.tool.onPointerDown(null, down(0, 0.04))
    for (const call of t.scene.deform.mock.calls) expect(JSON.parse(call[1]).angle).toBe(0)
  })
})

describe('DeformTool audit — side-face grips in the standard views', () => {
  // F13: held, how a side-on drag maps to an amount is a design choice.
  it.fails('a small pointer move in Top view is a small taper', () => {
    const t = setup('taper')
    const top: [number, number, number] = [0, 0.001, -1]
    t.tool.onPointerDown(null, through([0.012, 0.052, 0.5], top))
    if (!t.tool.capturingInput()) return // shown as not draggable
    t.tool.onPointerMove(null, through([0.012, 0.062, 0.5], top))
    t.tool.onPointerDown(null, through([0.012, 0.062, 0.5], top))
    for (const call of t.scene.deform.mock.calls) {
      const ratio = JSON.parse(call[1]).ratio
      expect(ratio).toBeGreaterThan(0.5)
      expect(ratio).toBeLessThan(2)
    }
  })

  // F14: held, how a side-on drag maps to an amount is a design choice.
  it.fails('a drag from the top grip in a parallel Front view changes the solid or says why not', () => {
    const t = setup('taper')
    const front: [number, number, number] = [0, 1, 0]
    t.tool.onPointerDown(null, through([0.012, 0, 1.005], front))
    expect(t.tool.capturingInput() || t.onToast.mock.calls.length > 0).toBe(true)
    if (!t.tool.capturingInput()) return
    t.tool.onPointerMove(null, through([0.04, 0, 1.005], front))
    t.tool.onPointerDown(null, through([0.04, 0, 1.005], front))
    expect(t.scene.deform.mock.calls.length + t.onToast.mock.calls.length).toBeGreaterThan(0)
  })
})

describe('DeformTool audit — clicks that do nothing', () => {
  // F18: held, a new message needs a ledger row and the maintainer.
  it.fails('a base line of zero length says why', () => {
    const t = setup('bend-to-path', pathScene())
    const p = { x: 0, y: 0, z: 0, kind: 'endpoint' as const }
    t.tool.onPointerDown(p, down(0, 0))
    const before = t.tool.statusHint()
    t.tool.onPointerDown(p, down(0, 0))
    expect(t.onToast.mock.calls.length > 0 || t.tool.statusHint() !== before).toBe(true)
  })

  // F19: held, once-per-arm is a convention shared with other tools.
  it.fails('a second click on something Deform cannot take says so again', () => {
    const t = setup('twist', {}, [])
    t.tool.setSelectionAcquirer(() => [{ kind: 'group', id: 3n }])
    t.tool.onPointerDown(null, down(0, 0))
    t.tool.onPointerDown(null, down(0, 0))
    expect(t.onToast).toHaveBeenCalledTimes(2)
  })
})
