/** Fillet on an unevenly scaled component, through the real kernel. */
import { readFile } from 'node:fs/promises'
import { dirname, resolve } from 'node:path'
import { fileURLToPath } from 'node:url'
import * as THREE from 'three'
import { beforeAll, describe, expect, it, vi } from 'vitest'
import init, { Scene } from '../wasm/pkg/wasm_api.js'
import { FilletTool, type FilletHooks } from './FilletTool'
import { resetFilletSettingsForTest } from './filletSettings'
import type { Ray } from '../viewport/math'
import { setLengthUnit } from '../settings/units'
import { requiresPreview } from '../test/requiresPreview'

const here = dirname(fileURLToPath(import.meta.url))

beforeAll(async () => {
  await init({ module_or_path: await readFile(resolve(here, '../wasm/pkg/wasm_api_bg.wasm')) })
})

const down = (x: number, y: number): Ray => ({ origin: [x, y, 10], direction: [0, 0, -1] })

describe('Fillet inside an unevenly scaled component', () => {
  // Finding D-05:
  it('makes the fillet, or shows it blocked before the commit', (ctx) => {
    requiresPreview(ctx, 'fillet')
    resetFilletSettingsForTest()
    setLengthUnit('mm')
    const scene = new Scene()
    const sketch = scene.begin_sketch_on_plane(0, 0, 0, 0, 0, 1)
    const c: Array<[number, number]> = [[0, 0], [0.3, 0], [0.3, 0.1], [0, 0.1]]
    for (let i = 0; i < 4; i++) {
      const a = c[i]
      const b = c[(i + 1) % 4]
      scene.sketch_add_segment(sketch, a[0], a[1], 0, b[0], b[1], 0)
    }
    const box = scene.extrude_region(sketch, scene.sketch_regions(sketch)[0], 0.1)
    const instance = scene.make_component(new Uint8Array([0]), new BigUint64Array([box]))
    scene.transform_instance(instance, new Float64Array([2, 0, 0, 0, 0, 1, 0, 0, 0, 0, 1, 0]))
    const hooks = {
      onCommit: vi.fn(),
      onSketchChange: vi.fn(),
      onToast: vi.fn(),
      onMeasurement: vi.fn(),
      requestRender: vi.fn(),
      setFaceMask: vi.fn(() => true),
      clearFaceMask: vi.fn(),
    }
    const tool = new FilletTool(scene, new THREE.Group(), hooks as unknown as FilletHooks, { schedule: (cb) => cb() })
    const ray = down(0.3, 0.002)
    tool.onPointerScreenMove(100, 100)
    tool.onPointerMove(null, ray)
    tool.onPointerDown(null, ray)
    tool.onPointerUp(null, ray)
    for (const k of ['1', '0']) tool.onKey({ key: k } as KeyboardEvent)
    const blockedBefore = hooks.onMeasurement.mock.calls.some((call) => call[1]?.blocked !== undefined)
    const toastsBefore = hooks.onToast.mock.calls.length
    tool.onKey({ key: 'Enter' } as KeyboardEvent)
    const refusals = hooks.onToast.mock.calls.slice(toastsBefore).map((call) => String(call[0]))
    expect(blockedBefore ? [] : refusals).toEqual([])
    expect(blockedBefore || hooks.onCommit.mock.calls.length > 0).toBe(true)
    setLengthUnit('m')
  })
})

/** A 300 x 100 x 100 mm box made a component, with a tool over it. */
function component() {
  resetFilletSettingsForTest()
  setLengthUnit('mm')
  const scene = new Scene()
  const sketch = scene.begin_sketch_on_plane(0, 0, 0, 0, 0, 1)
  const c: Array<[number, number]> = [[0, 0], [0.3, 0], [0.3, 0.1], [0, 0.1]]
  for (let i = 0; i < 4; i++) {
    const a = c[i]
    const b = c[(i + 1) % 4]
    scene.sketch_add_segment(sketch, a[0], a[1], 0, b[0], b[1], 0)
  }
  const box = scene.extrude_region(sketch, scene.sketch_regions(sketch)[0], 0.1)
  const instance = scene.make_component(new Uint8Array([0]), new BigUint64Array([box]))
  const hooks = {
    onCommit: vi.fn(),
    onSketchChange: vi.fn(),
    onToast: vi.fn(),
    onMeasurement: vi.fn(),
    requestRender: vi.fn(),
    setFaceMask: vi.fn(() => true),
    clearFaceMask: vi.fn(),
  }
  const tool = new FilletTool(scene, new THREE.Group(), hooks as unknown as FilletHooks, { schedule: (cb) => cb() })
  const click = (x: number, y: number): void => {
    const ray = down(x, y)
    tool.onPointerScreenMove(x * 1000, y * 1000)
    tool.onPointerMove(null, ray)
    tool.onPointerDown(null, ray)
    tool.onPointerUp(null, ray)
  }
  const type = (...keys: string[]): void => {
    for (const key of keys) tool.onKey({ key } as KeyboardEvent)
  }
  return { scene, instance, hooks, tool, click, type }
}

const STRETCH = new Float64Array([2, 0, 0, 0, 0, 1, 0, 0, 0, 0, 1, 0])

describe('an existing blend in an unevenly scaled component', () => {
  it('shows Delete blocked, with no toast', (ctx) => {
    requiresPreview(ctx, 'fillet')
    const { scene, instance, hooks, tool, click, type } = component()
    click(0.15, 0.002)
    type('1', '0', 'Enter')
    expect(hooks.onCommit).toHaveBeenCalledTimes(1)
    scene.transform_instance(instance, STRETCH)
    tool.onDocumentChanged?.()
    hooks.onMeasurement.mockClear()
    tool.onPointerScreenMove(300, 3)
    tool.onPointerMove(null, down(0.3, 0.002))
    expect(tool.statusHint()).toContain('Make this component unique')
    type('Delete')
    expect(hooks.onToast).not.toHaveBeenCalled()
    expect(hooks.onCommit).toHaveBeenCalledTimes(1)
    expect(hooks.onMeasurement.mock.calls.some((call) => call[1]?.blocked !== undefined)).toBe(true)
    setLengthUnit('m')
  })
})

describe('picks across an unscaled and an unevenly scaled instance', () => {
  it('commit through the unscaled one picked first', (ctx) => {
    requiresPreview(ctx, 'fillet')
    const { scene, instance, hooks, tool, click, type } = component()
    scene.place_instance(scene.instance_def(instance)!, new Float64Array([1, 0, 0, 0, 0, 1, 0, 0.5, 0, 0, 1, 0]))
    scene.transform_instance(instance, STRETCH)
    tool.setShiftHeld(true)
    click(0.15, 0.502)
    click(0.3, 0.098)
    tool.setShiftHeld(false)
    type('1', '0', 'Enter')
    expect(hooks.onToast).not.toHaveBeenCalled()
    expect(hooks.onCommit).toHaveBeenCalledTimes(1)
    setLengthUnit('m')
  })
})
