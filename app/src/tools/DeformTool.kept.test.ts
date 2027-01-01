/**
 * DeformTool: a typed entry keeps every character it is given, and text that
 * cannot be read commits nothing.
 */
import { describe, it, expect, vi } from 'vitest'
import { i18n } from '@lingui/core'
import * as THREE from 'three'
import { DeformTool, DEFORM_BUSY_REFUSED, DEFORM_PREVIEW_SKIPPED_HINT, limitInRefusal, sidedAmount, typedEcho } from './DeformTool'
import { nextPaint } from '../paint'
import type { Scene as WasmScene } from '../wasm/loader'
import type { Ray } from '../viewport/math'
import type { NodeRef } from '../panels/treeModel'
import type { Snap } from './types'
import type { DeformMode } from './deformMode'
import { describeEndedWindow, shiftableHistory } from '../test/endedWindowSuite'

const OBJECT = 5n
const selection: NodeRef[] = [{ kind: 'object', id: OBJECT }]

const meshStub = () => ({
  positions: () => new Float32Array([0, 0, 0, 1, 0, 0, 0, 1, 0]),
  normals: () => new Float32Array([0, 0, 1, 0, 0, 1, 0, 0, 1]),
  indices: () => new Uint32Array([0, 1, 2]),
  edge_positions: () => new Float32Array([0, 0, 0, 1, 0, 0]),
  free: vi.fn(),
})

/** A 0.1 x 0.1 x 1 bar standing on the ground, as the renderer names it. */
function objectsGroup(): THREE.Group {
  const root = new THREE.Group()
  const g = new THREE.Group()
  g.name = `Object_${OBJECT}`
  const mesh = new THREE.Mesh(new THREE.BoxGeometry(0.1, 0.1, 1), new THREE.MeshBasicMaterial())
  mesh.position.set(0, 0, 0.5)
  g.add(mesh)
  root.add(g)
  root.updateMatrixWorld(true)
  return root
}

function key(k: string): KeyboardEvent {
  return { key: k, ctrlKey: false, metaKey: false } as KeyboardEvent
}
function typeText(tool: DeformTool, text: string): void {
  for (const c of text) tool.onKey(key(c))
}
const down = (x: number, y: number): Ray => ({ origin: [x, y, 5], direction: [0, 0, -1] })
const lastJson = (fn: ReturnType<typeof vi.fn>) => JSON.parse(fn.mock.calls.at(-1)![1] as string)

function setup(mode: DeformMode, over: Record<string, unknown> = {}, sel: NodeRef[] = selection) {
  let gen = 1n
  const scene = {
    deform_preview: vi.fn(() => meshStub()),
    deform: vi.fn(() => { gen += 1n; return { free: vi.fn() } }),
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
  const preview = new THREE.Group()
  const onCommit = vi.fn()
  const onToast = vi.fn()
  const onMeasurement = vi.fn()
  const tool = new DeformTool(
    scene as unknown as WasmScene, preview, objectsGroup(), sel, onCommit, onToast, onMeasurement, mode,
  )
  return { scene, tool, preview, onCommit, onToast, onMeasurement }
}

/** Click the top face of the bar at its center-ish (off the axis for angles). */
function grabTop(t: ReturnType<typeof setup>, x = 0.04, y = 0) {
  t.tool.onPointerMove(null, down(x, y))
  t.tool.onPointerDown(null, down(x, y))
}

const UNREADABLE = ['1,000.5', '1.2.3']

const box = (t: ReturnType<typeof setup>) => t.onMeasurement.mock.calls.at(-1)![0] as string

describe.each(UNREADABLE)('DeformTool, typed %s', (text) => {
  it.each(['twist', 'taper'] as const)('%s drag: keeps every character and Enter commits nothing', (mode) => {
    const t = setup(mode)
    grabTop(t)
    typeText(t.tool, text)
    expect(box(t)).toContain(text)
    t.tool.onKey(key('Enter'))
    expect(t.scene.deform).not.toHaveBeenCalled()
  })

  it('retype: keeps every character and Enter redoes nothing', () => {
    const t = setup('twist')
    grabTop(t)
    typeText(t.tool, '30')
    t.tool.onKey(key('Enter'))
    expect(t.scene.deform).toHaveBeenCalledTimes(1)
    typeText(t.tool, text)
    expect(box(t)).toContain(text)
    t.tool.onKey(key('Enter'))
    expect(t.scene.scene_undo).not.toHaveBeenCalled()
    expect(t.scene.deform).toHaveBeenCalledTimes(1)
  })
})
