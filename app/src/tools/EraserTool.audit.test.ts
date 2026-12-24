/**
 * Reproducing tests for Eraser defects. A fake scene and host stand in for
 * wasm and the viewport, as in EraserTool.test.ts.
 */
import { requiresPreview } from '../test/requiresPreview'
import { describe, it, expect, vi } from 'vitest'
import * as THREE from 'three'
import { EraserTool, type EraserHost } from './EraserTool'
import type { Snap, StrokeSolid } from './types'
import type { NodeRef, SelItem } from '../panels/treeModel'
import type { Scene as WasmScene } from '../wasm/loader'
import type { Ray } from '../viewport/math'
import { SnapService } from '../viewport/snapService'

const RAY: Ray = { origin: [0, 0, 5], direction: [0, 0, -1] }

interface Probe { item: SelItem | null; viaEdge: boolean; solid: StrokeSolid | null }

function makeTool(sceneOverrides: Record<string, unknown> = {}, crease = false) {
  const gone = { value: false }
  const scene = {
    edge_smoothness: () => {
      if (gone.value) throw new Error('UnknownEdge')
      return 0
    },
    logical_edge: (_o: bigint, e: bigint) => ({ edges: () => new BigUint64Array(gone.value ? [] : [e]), free: vi.fn() }),
    edge_is_creased: () => false,
    edge_endpoints: () => (gone.value ? undefined : new Float64Array([0, 0, 0, 1, 0, 0])),
    plane_units_json: () => '{"units":[],"regions":[]}',
    node_locked: () => false,
    node_frozen: () => undefined,
    node_parent: () => undefined,
    owner_definition: () => undefined,
    instances_of: () => [],
    group_members: () => [],
    instance_def: () => undefined,
    definition_usage: () => 1,
    group_ids: () => [],
    instance_ids: () => [],
    object_ids: () => [],
    ...sceneOverrides,
  }
  let pick: (x: number, y: number) => Probe | null = () => null
  const host: EraserHost = {
    clickAt: vi.fn((x: number, y: number) => pick(x, y)?.item ?? null),
    sampleAt: vi.fn((x: number, y: number) => {
      const p = pick(x, y)
      return { pick: p?.item == null ? null : { item: p.item, viaEdge: p.viaEdge }, solid: p?.solid ?? null }
    }),
    resolveRef: vi.fn(() => null),
    select: vi.fn(),
    clearSelection: vi.fn(),
    runDelete: vi.fn(),
    onCreaseCommit: vi.fn(),
  }
  const preview = new THREE.Group()
  const tool = new EraserTool(scene as unknown as WasmScene, preview, host, vi.fn(), () => crease)
  return { tool, host, preview, gone, setPick: (fn: (x: number, y: number) => Probe | null) => { pick = fn } }
}

function press(tool: EraserTool, x: number) {
  tool.onPointerMove(null, RAY)
  tool.onPointerScreenMove(x, 0)
  tool.onPointerDown(null, RAY)
  tool.onPointerRawDown(x, 0)
}

function move(tool: EraserTool, x: number) {
  tool.onPointerMove(null, RAY)
  tool.onPointerScreenMove(x, 0)
}

describe('EraserTool audit', () => {
  // D10
  it('a drag that stays on one group, from one part to another, erases nothing', () => {
    const t = makeTool()
    const group: NodeRef = { kind: 'group', id: 8n }
    // Two member faces side by side: different Objects, the same selectable group.
    t.setPick((x) => ({ item: group, viaEdge: false, solid: { key: x < 50 ? '1:' : '2:', depth: 1, item: group } }))
    press(t.tool, 0)
    move(t.tool, 40)
    move(t.tool, 80)
    t.tool.onPointerUp(null, RAY)
    expect(t.host.runDelete).not.toHaveBeenCalled()
  })

  // D14
  // D14 held: the per-event sample cap is a deliberate stall guard.
  it.fails('a single long pointer move still catches a guide it crosses', () => {
    const t = makeTool()
    // The guide is picked within the 8 px guide radius of x = 762.
    t.setPick((x) => (Math.abs(x - 762) <= 8 ? { item: { kind: 'guide', id: 4n }, viaEdge: false, solid: null } : null))
    press(t.tool, 0)
    move(t.tool, 1500)
    t.tool.onPointerUp(null, RAY)
    expect(t.host.runDelete).toHaveBeenCalledWith([], [4n], [])
  })

  // D23
  it('undo drops the crease hover for an edge that is gone, without a pointer move', (ctx) => {
    requiresPreview(ctx, 'smooth')
    const t = makeTool({}, true)
    const snap: Snap = { x: 0, y: 0, z: 0, kind: 'edge', object: 1n, element: 2n, elementKind: 'edge' }
    const idle = t.tool.statusHint()
    t.tool.setCreaseModifier(true)
    t.tool.onPointerMove(snap, RAY)
    expect(t.preview.children.length).toBe(1)
    t.gone.value = true
    t.tool.onHistoryChanged()
    expect(t.preview.children.length).toBe(0)
    expect(t.tool.statusHint()).toBe(idle)
  })

  // D25
  it('shows no block line over an item that only holds newer data, which the click erases', () => {
    const node: NodeRef = { kind: 'object', id: 7n }
    const t = makeTool({
      node_frozen: () => node,
      node_frozen_reason: () => 'newer',
      node_newer_json: () => '{"since":"9.9.0","readonly":true,"approx":false}',
    })
    t.setPick(() => ({ item: node, viaEdge: true, solid: null }))
    t.tool.onPointerScreenMove(100, 100)
    const hint = t.tool.hoverHint()
    press(t.tool, 100)
    t.tool.onPointerUp(null, RAY)
    expect(t.host.runDelete).toHaveBeenCalledWith([node], [], [])
    expect(hint).toBeNull()
  })
})

describe('Eraser audit: sampling along a drag', () => {
  it('leaves the live pointer\'s snap hold alone', () => {
    const svc = new SnapService({ snap: () => undefined } as unknown as WasmScene)
    const basis = { kind: 'perspective', fovYDeg: 45 } as const
    const held = svc.resolve(RAY, 800, basis).snap
    svc.resolveUnheld({ origin: [3, 0, 5], direction: [0, 0, -1] }, 800, basis)
    expect((svc as unknown as { lastSnap: unknown }).lastSnap).toBe(held)
  })
})
