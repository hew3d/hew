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
import { noteTypedAttempt } from './typedEntry'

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

  // F5. A typed 0 in a twist or bend is "no change", not an unusable amount.
  it('an unusable typed amount says why on Enter', () => {
    const cases: [DeformMode, string][] = [
      ['taper', '0'], ['taper', '0%'], ['taper', '-5'],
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

  // F12
  it('a decimal comma is never read as a ten times larger number', () => {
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

describe('DeformTool audit — a typed zero in a twist or bend drag', () => {
  for (const mode of ['twist', 'bend'] as const) {
    it(`${mode}: ends the drag with no kernel call, no undo entry and no toast`, () => {
      const t = setup(mode)
      grabTop(t)
      const dragging = t.tool.statusHint()
      t.tool.onPointerMove(null, down(0, 0.04))
      typeIn(t.tool, '0')
      expect(t.scene.deform).not.toHaveBeenCalled()
      expect(t.scene.scene_undo).not.toHaveBeenCalled()
      expect(t.scene.history_generation()).toBe(1n)
      expect(t.onCommit).not.toHaveBeenCalled()
      expect(t.onToast).not.toHaveBeenCalled()
      // The box is left empty, not red.
      expect(t.onMeasurement.mock.calls.at(-1)).toEqual([''])
      expect(toolHasArmedGesture(t.tool)).toBe(false)
      // Back at the grip stage.
      expect(t.tool.statusHint()).not.toBe(dragging)
    })
  }
})

describe('DeformTool audit — side-face grips in the standard views', () => {
  // F13
  it('a small pointer move in Top view is a small taper', () => {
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

  // F14
  it('a drag from the top grip in a parallel Front view changes the solid or says why not', () => {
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
  // F18
  it('a base line of zero length says why', () => {
    const t = setup('bend-to-path', pathScene())
    const p = { x: 0, y: 0, z: 0, kind: 'endpoint' as const }
    t.tool.onPointerDown(p, down(0, 0))
    const before = t.tool.statusHint()
    t.tool.onPointerDown(p, down(0, 0))
    expect(t.onToast.mock.calls.length > 0 || t.tool.statusHint() !== before).toBe(true)
  })

  // F19
  it('a second click on something Deform cannot take says so again', () => {
    const t = setup('twist', {}, [])
    t.tool.setSelectionAcquirer(() => [{ kind: 'group', id: 3n }])
    t.tool.onPointerDown(null, down(0, 0))
    t.tool.onPointerDown(null, down(0, 0))
    expect(t.onToast).toHaveBeenCalledTimes(2)
  })
})

describe('DeformTool audit — the red box', () => {
  const last = (t: T) => t.onMeasurement.mock.calls.at(-1)!

  it('the next digit replaces a refused amount', () => {
    const t = setup('twist')
    grabTop(t)
    typeIn(t.tool, '3/4')
    // The viewport notes every Enter before the tool sees it.
    noteTypedAttempt()
    typeIn(t.tool, '45')
    expect(spec(t).angle).toBeCloseTo(Math.PI / 4, 9)
  })

  it('stays red with a plain sentence while the pointer moves, and clears on the next edit', () => {
    const t = setup('taper')
    grabTop(t)
    typeIn(t.tool, '0%')
    expect(last(t)[1]?.blocked).toEqual({ code: 'TypedValueUnused', reason: expect.stringContaining('greater than zero') })
    t.tool.onPointerMove(null, down(0.06, 0))
    expect(last(t)[0]).toBe('0%')
    expect(last(t)[1]?.blocked).toBeDefined()
    t.tool.onKey(key('Backspace'))
    expect(last(t)[1]?.blocked).toBeUndefined()
  })

  it('keeps a refused retype in the box, red, and takes a corrected one', () => {
    const t = twisted()
    typeIn(t.tool, '3/4')
    expect(last(t)[0]).toBe('3/4')
    expect(last(t)[1]?.blocked?.reason).toContain('3/4')
    for (let i = 0; i < 3; i++) t.tool.onKey(key('Backspace'))
    typeIn(t.tool, '45')
    expect(t.scene.deform).toHaveBeenCalledTimes(2)
    expect(spec(t).angle).toBeCloseTo(Math.PI / 4, 9)
  })
})

describe('DeformTool audit — a twist grabbed edge-on', () => {
  const front: [number, number, number] = [0, 1, 0]

  it('takes sideways travel as the angle, following the near side of the solid', () => {
    const t = setup('twist')
    t.tool.onPointerDown(null, through([0.012, 0, 1.005], front))
    t.tool.onPointerMove(null, through([0.012, 0, 1.005], front))
    t.tool.onPointerMove(null, through([0.512, 0, 1.005], front))
    t.tool.onPointerDown(null, through([0.512, 0, 1.005], front))
    // Half the bar's length of travel.
    expect(spec(t).angle).toBeCloseTo(1, 6)
  })
})

describe('DeformTool audit — the ghost after a change', () => {
  const lastPreview = (t: T) => JSON.parse(t.scene.deform_preview.mock.calls.at(-1)![1])
  const dragging = () => {
    const t = setup('twist')
    grabTop(t, 0.04, 0)
    t.tool.onPointerMove(null, down(0, 0.04))
    t.scene.deform_preview.mockClear()
    return t
  }

  it.each(['onHistoryChanged', 'onDocumentChanged'] as const)('is redrawn at once on %s', (hook) => {
    const t = dragging()
    t.tool[hook]()
    expect(t.scene.deform_preview).toHaveBeenCalledTimes(1)
    expect(lastPreview(t).angle).toBeCloseTo(Math.PI / 2, 2)
  })

  it('draws no ghost on a change before the pointer has moved', () => {
    const t = setup('twist')
    grabTop(t, 0.04, 0)
    t.tool.onDocumentChanged()
    expect(t.scene.deform_preview).not.toHaveBeenCalled()
  })

  it('redraws the Bend to Path ghost at once on a change', () => {
    const t = setup('bend-to-path', pathScene())
    t.tool.onPointerDown({ x: 0, y: 0, z: 0, kind: 'endpoint' }, down(0, 0))
    t.tool.onPointerDown({ x: 0, y: 0, z: 1, kind: 'endpoint' }, down(0, 0))
    t.tool.onPointerDown(null, down(0.5, 0))
    t.scene.deform_preview.mockClear()
    t.tool.onDocumentChanged()
    expect(t.scene.deform_preview).toHaveBeenCalledTimes(1)
  })
})

describe('DeformTool audit — the base line message', () => {
  const p = { x: 0, y: 0, z: 0, kind: 'endpoint' as const }

  it('shows the click blocked while the pointer is on the first point', () => {
    const t = setup('bend-to-path', pathScene())
    t.tool.onPointerDown(p, down(0, 0))
    expect(t.tool.hoverHint()).toBeNull()
    t.tool.onPointerMove(p, down(0, 0))
    expect(t.tool.hoverHint()).toBe('Click a second point, different from the first.')
    t.tool.onPointerMove({ ...p, z: 0.5 }, down(0, 0.01))
    expect(t.tool.hoverHint()).toBeNull()
  })

  it('asks for a different second point after a click on the first one', () => {
    const t = setup('bend-to-path', pathScene())
    t.tool.onPointerDown(p, down(0, 0))
    t.tool.onPointerDown(p, down(0, 0))
    expect(t.tool.statusHint()).toBe('Click a second point, different from the first.')
    t.tool.onPointerDown({ ...p, z: 1 }, down(0, 0))
    expect(t.tool.statusHint()).toMatch(/Click the path/)
  })
})

describe('DeformTool audit — taper seen at an angle', () => {
  const view: [number, number, number] = [-1, -1, -1]

  it('keeps the grabbed corner under the pointer', () => {
    const t = setup('taper')
    t.tool.onPointerDown(null, through([0.04, 0.04, 1], view))
    const ratio = () => JSON.parse(t.scene.deform_preview.mock.calls.at(-1)![1]).ratio
    t.tool.onPointerMove(null, through([0.02, 0.02, 1], view))
    expect(ratio()).toBeCloseTo(0.5, 6)
    t.tool.onPointerMove(null, through([0.08, 0.08, 1], view))
    expect(ratio()).toBeCloseTo(2, 6)
  })
})

describe('DeformTool audit — a retyped amount of another mode', () => {
  for (const [mode, buf] of [['bend', '60%'], ['bend', '400'], ['taper', '25°']] as const) {
    it(`keeps ${buf} in the ${mode} box`, () => {
      const t = setup(mode)
      grabTop(t)
      typeIn(t.tool, mode === 'bend' ? '30' : '60%')
      expect(t.scene.deform).toHaveBeenCalledTimes(1)
      typeIn(t.tool, buf)
      expect(t.onToast).toHaveBeenCalledTimes(1)
      expect(t.onMeasurement.mock.calls.at(-1)?.[0]).toContain(buf.replace('°', ''))
      expect(t.scene.deform).toHaveBeenCalledTimes(1)
    })
  }
})
