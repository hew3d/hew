/**
 * A length typed before the profile click sweeps that length, as Enter does.
 * A length the kernel will not take leaves the click without effect and the
 * box red.
 */
import { afterAll, beforeAll, describe, it, expect, vi } from 'vitest'
import * as THREE from 'three'
import { FollowMeTool } from './FollowMeTool'
import { getLengthUnit, setLengthUnit } from '../settings/units'
import type { Scene as WasmScene } from '../wasm/loader'
import type { Ray } from '../viewport/math'

const prevUnit = getLengthUnit()
beforeAll(() => setLengthUnit('m'))
afterAll(() => setLengthUnit(prevUnit))

const RAY: Ray = { origin: [0, 0, 5], direction: [0, 0, -1] }

function sweep(text: string, refuseLength: boolean) {
  const along = vi.fn((...args: unknown[]) => {
    if (refuseLength && args[4] !== undefined) throw new Error('DegeneratePath: too short')
    return 77n
  })
  const scene = {
    pick_sketch_edge: vi.fn(() => ({ sketch: () => 9n, edge: () => 1n, free: vi.fn() })),
    pick_face: vi.fn(() => undefined),
    pick_sketch_region: vi.fn(() => ({ sketch: () => 5n, region: () => 6n, free: vi.fn() })),
    sketch_edge_island: vi.fn(() => 5n),
    sketch_island_edges: vi.fn(() => new BigUint64Array([1n])),
    sketch_curve_edges: vi.fn(() => new BigUint64Array([])),
    sketch_edge_endpoints: vi.fn(() => new Float64Array([0, 0, 0, 1, 0, 0])),
    node_parent: vi.fn(() => undefined),
    follow_me_along_edges: along,
  }
  const onToast = vi.fn()
  const onMeasurement = vi.fn()
  const tool = new FollowMeTool(scene as unknown as WasmScene, new THREE.Group(), vi.fn(), onToast, onMeasurement, [])
  tool.onPointerDown(null, RAY)
  for (const key of text) tool.onKey({ key } as KeyboardEvent)
  tool.onPointerDown(null, RAY)
  tool.onPointerUp(null, RAY)
  return { along, onToast, onMeasurement, tool }
}

describe('FollowMeTool: a typed length and a profile click', () => {
  it('sweeps the typed length', () => {
    const { along } = sweep('0.5', false)
    expect(along).toHaveBeenCalledTimes(1)
    expect(along.mock.calls[0][4]).toBe(0.5)
  })

  it('ignores the click and shows the box red when the length is refused', () => {
    const { along, onToast, onMeasurement } = sweep('9', true)
    expect(along.mock.calls.map((c) => c[4])).toEqual([9])
    expect(onToast).not.toHaveBeenCalled()
    expect(onMeasurement.mock.calls.at(-1)?.[0]).toContain('9')
    expect(onMeasurement.mock.calls.at(-1)?.[1]?.blocked.reason).toBeTruthy()
  })
})

describe('FollowMeTool: an unreadable length typed before a profile click', () => {
  it('sweeps nothing and the box is red', () => {
    const { along, onToast, onMeasurement, tool } = sweep('1,000.5', false)
    expect(along).not.toHaveBeenCalled()
    expect(onToast).not.toHaveBeenCalled()
    expect(tool.typedEntryClass()).toBe('invalid')
    expect(onMeasurement.mock.calls.at(-1)?.[1]?.blocked?.code).toBe('TypedValueUnused')
  })
})

describe('FollowMeTool: a length a profile click refused', () => {
  function refused() {
    const made = sweep('9', true)
    const press = (...keys: string[]) => { for (const key of keys) made.tool.onKey({ key } as KeyboardEvent) }
    return { ...made, press }
  }

  it('Enter does nothing more and the box stays red', () => {
    const { along, onToast, onMeasurement, press } = refused()
    press('Enter')
    expect(along).toHaveBeenCalledTimes(1)
    expect(onToast).not.toHaveBeenCalled()
    expect(onMeasurement.mock.calls.at(-1)?.[1]?.blocked).toBeDefined()
  })

  it('the next digit replaces it', () => {
    const { onMeasurement, press } = refused()
    press('2')
    expect(onMeasurement.mock.calls.at(-1)?.[0]).not.toContain('9')
    expect(onMeasurement.mock.calls.at(-1)?.[0]).toContain('2')
  })
})

describe('FollowMeTool: a refusal belongs to the profile it was judged on', () => {
  /** A length region 6 refuses and any other region takes. */
  function refusedOn6() {
    let region = 6n
    let refuse = true
    const along = vi.fn((...args: unknown[]) => {
      if (refuse && args.includes(6n) && args[4] !== undefined) throw new Error('DegeneratePath: too short')
      return 77n
    })
    const scene = {
      pick_sketch_edge: vi.fn(() => ({ sketch: () => 9n, edge: () => 1n, free: vi.fn() })),
      pick_face: vi.fn(() => undefined),
      pick_sketch_region: vi.fn(() => ({ sketch: () => 5n, region: () => region, free: vi.fn() })),
      sketch_edge_island: vi.fn(() => 5n),
      sketch_island_edges: vi.fn(() => new BigUint64Array([1n])),
      sketch_curve_edges: vi.fn(() => new BigUint64Array([])),
      sketch_edge_endpoints: vi.fn(() => new Float64Array([0, 0, 0, 1, 0, 0])),
      node_parent: vi.fn(() => undefined),
      follow_me_along_edges: along,
    }
    const onToast = vi.fn()
    const onMeasurement = vi.fn()
    const tool = new FollowMeTool(scene as unknown as WasmScene, new THREE.Group(), vi.fn(), onToast, onMeasurement, [])
    tool.onPointerDown(null, RAY)
    tool.onKey({ key: '9' } as KeyboardEvent)
    tool.onPointerDown(null, RAY)
    tool.onPointerUp(null, RAY)
    return {
      along, onToast, tool,
      hover: (next: bigint) => { region = next; tool.onPointerMove(null, { ...RAY }) },
      enter: () => tool.onKey({ key: 'Enter' } as KeyboardEvent),
      blocked: () => onMeasurement.mock.calls.at(-1)?.[1]?.blocked,
      allow: () => { refuse = false },
    }
  }

  it('Enter sweeps another profile, whose box is not red', () => {
    const { along, onToast, hover, enter, blocked } = refusedOn6()
    hover(7n)
    expect(blocked()).toBeUndefined()
    enter()
    expect(along).toHaveBeenCalledTimes(2)
    expect(onToast).not.toHaveBeenCalled()
  })

  it('a unit change makes the same digits another length, which Enter sweeps', () => {
    const { along, hover, enter, blocked, allow } = refusedOn6()
    allow()
    setLengthUnit('mm')
    try {
      hover(6n)
      expect(blocked()).toBeUndefined()
      enter()
      expect(along).toHaveBeenCalledTimes(2)
    } finally {
      setLengthUnit('m')
    }
  })

  it('is red again back on the refused profile, where Enter does nothing', () => {
    const { along, hover, enter, blocked } = refusedOn6()
    hover(7n)
    hover(6n)
    expect(blocked()).toBeDefined()
    enter()
    expect(along).toHaveBeenCalledTimes(1)
  })

  it('a change to the document lifts it', () => {
    const { along, tool, enter, blocked, allow } = refusedOn6()
    allow()
    tool.onDocumentChanged()
    expect(blocked()).toBeUndefined()
    enter()
    expect(along).toHaveBeenCalledTimes(2)
  })
})

describe('FollowMeTool: a refusal and the path it was judged on', () => {
  /** A length of 9 the kernel refuses; anything else it takes. */
  function refused(preselected = false) {
    const fail = vi.fn((...args: unknown[]) => {
      if (args.includes(9)) throw new Error('DegeneratePath: too short')
      return 77n
    })
    let overFace = false
    const scene = {
      pick_sketch_edge: vi.fn(() => ({ sketch: () => 9n, edge: () => 1n, free: vi.fn() })),
      pick_face: vi.fn(() => (overFace
        ? { object: () => 3n, face: () => 4n, depth: () => 1, instance: () => undefined, free: vi.fn() }
        : undefined)),
      pick_sketch_region: vi.fn(() => (overFace ? undefined : { sketch: () => 5n, region: () => 6n, free: vi.fn() })),
      sketch_edge_island: vi.fn(() => 5n),
      sketch_island_edges: vi.fn(() => new BigUint64Array([1n])),
      sketch_curve_edges: vi.fn(() => new BigUint64Array([])),
      sketch_edge_endpoints: vi.fn(() => new Float64Array([0, 0, 0, 1, 0, 0])),
      node_parent: vi.fn(() => undefined),
      follow_me_along_edges: fail,
      follow_me_around_face: fail,
    }
    // The preselection itself is read elsewhere; hand the tool its path.
    const spy = preselected
      ? vi.spyOn(FollowMeTool.prototype as unknown as { _pathFromSelection: () => unknown }, '_pathFromSelection')
          .mockReturnValue({ kind: 'edges', sketchHandle: 9n, edgeHandles: [1n] })
      : null
    const onToast = vi.fn()
    const onMeasurement = vi.fn()
    const tool = new FollowMeTool(scene as unknown as WasmScene, new THREE.Group(), vi.fn(), onToast, onMeasurement, [])
    spy?.mockRestore()
    const click = () => { tool.onPointerDown(null, RAY); tool.onPointerUp(null, RAY) }
    const press = (...keys: string[]) => { for (const key of keys) tool.onKey({ key } as KeyboardEvent) }
    if (!preselected) click()
    press('9')
    click()
    return {
      tool, click, press, onToast, onMeasurement, along: fail,
      clickFace: () => { overFace = true; click(); overFace = false },
      hover: () => tool.onPointerMove(null, { ...RAY }),
      shown: () => String(onMeasurement.mock.calls.at(-1)?.[0] ?? ''),
      blocked: () => onMeasurement.mock.calls.at(-1)?.[1]?.blocked,
    }
  }

  it('a click that re-picks a preselected path drops the refusal and reports the entry again', () => {
    const r = refused(true)
    expect(r.blocked()).toBeDefined()
    r.clickFace()
    expect(r.shown()).toContain('9')
    expect(r.blocked()).toBeUndefined()
    r.hover()
    expect(r.blocked()).toBeUndefined()
    r.press('Enter')
    expect(r.along).toHaveBeenCalledTimes(2)
  })

  it('cancel forgets the refusal', () => {
    const r = refused()
    r.tool.cancel()
    r.click()
    r.press('9')
    r.hover()
    expect(r.blocked()).toBeUndefined()
  })
})
