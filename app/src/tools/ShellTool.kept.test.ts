/**
 * ShellTool: a typed entry keeps every character it is given, and text that
 * cannot be read commits nothing.
 */
import { describe, it, expect, vi } from 'vitest'
import * as THREE from 'three'
import { ShellTool, shellSpecJson } from './ShellTool'
import type { NodeRef } from '../panels/treeModel'
import type { Scene as WasmScene } from '../wasm/loader'
import type { Ray } from '../viewport/math'
import { formatLength } from '../settings/units'

const RAY: Ray = { origin: [0, 0, 5], direction: [0, 0, -1] }
const BIG = 18446744073709551000n // above 2^53: must survive the JSON spec

/** A 1 m cube's vertex bounds, enough for the default wall. */
const CUBE = new Float32Array([0, 0, 0, 1, 1, 1])
const RING = new Float32Array([0, 0, 1, 1, 0, 1, 1, 1, 1, 0, 1, 1])

function previewMesh() {
  return {
    positions: () => new Float32Array([0, 0, 0, 1, 0, 0, 0, 1, 0]),
    normals: () => new Float32Array([0, 0, 1, 0, 0, 1, 0, 0, 1]),
    indices: () => new Uint32Array([0, 1, 2]),
    edge_positions: () => new Float32Array(),
    free: vi.fn(),
  }
}

function makeScene(opts: { hit?: { object: bigint; face: bigint; instance?: bigint } | null; previewThrows?: string; shellThrows?: string } = {}) {
  const hit = opts.hit === undefined ? { object: 7n, face: BIG } : opts.hit
  const shellCalls: unknown[][] = []
  const previewCalls: unknown[][] = []
  const scene = {
    pick_face: () =>
      hit === null
        ? undefined
        : { object: () => hit.object, face: () => hit.face, instance: () => hit.instance, free: vi.fn() },
    object_mesh: () => ({ positions: () => CUBE, free: vi.fn() }),
    face_boundary: () => RING,
    node_parent: () => undefined,
    shell_preview: vi.fn((...args: unknown[]) => {
      previewCalls.push(args)
      if (opts.previewThrows !== undefined) throw new Error(opts.previewThrows)
      return previewMesh()
    }),
    shell: vi.fn((...args: unknown[]) => {
      shellCalls.push(args)
      if (opts.shellThrows !== undefined) throw new Error(opts.shellThrows)
      return {
        objects_touched: () => new BigUint64Array([7n]),
        components_touched: () => new BigUint64Array(),
        instances_touched: () => new BigUint64Array(),
        free: vi.fn(),
      }
    }),
  }
  return { scene, shellCalls, previewCalls }
}

function makeTool(selection: NodeRef[] = [], opts: Parameters<typeof makeScene>[0] = {}) {
  const { scene, shellCalls, previewCalls } = makeScene(opts)
  const preview = new THREE.Group()
  const onCommit = vi.fn()
  const onToast = vi.fn()
  const onMeasurement = vi.fn()
  const tool = new ShellTool(scene as unknown as WasmScene, preview, selection, onCommit, onToast, onMeasurement)
  return { tool, scene, preview, shellCalls, previewCalls, onCommit, onToast, onMeasurement }
}

const key = (k: string) => ({ key: k, repeat: false }) as KeyboardEvent
const type = (tool: ShellTool, text: string) => {
  for (const k of text) tool.onKey(key(k))
}

const UNREADABLE = ['1,000.5', '1.2.3']

describe.each(UNREADABLE)('ShellTool, typed %s', (text) => {
  const armed = () => {
    const t = makeTool([{ kind: 'object', id: 7n }])
    type(t.tool, text)
    return t
  }
  const box = (t: ReturnType<typeof makeTool>) => t.onMeasurement.mock.calls.at(-1)![0] as string

  it('keeps every character', () => {
    expect(box(armed())).toContain(text)
  })

  it('Enter commits nothing and does not clear the entry', () => {
    const t = armed()
    t.tool.onKey(key('Enter'))
    t.tool.onKey(key('Enter'))
    expect(t.shellCalls).toHaveLength(0)
    t.tool.onKey(key('Backspace'))
    expect(box(t)).toContain(text.slice(0, -1))
  })
})

describe('ShellTool, an entry that stops reading', () => {
  it('never previews a prefix of it', () => {
    const t = makeTool()
    t.tool.onPointerDown(null, RAY)
    const before = t.previewCalls.at(-1)
    type(t.tool, '1.2')
    const prefix = t.previewCalls.at(-1)
    expect(prefix).not.toEqual(before)
    type(t.tool, '.')
    expect(t.previewCalls.at(-1)).toEqual(before)
    expect(t.onMeasurement.mock.calls.at(-1)?.[1]?.blocked?.code).toBe('TypedValueUnused')
  })
})
