/**
 * Reproducing tests for Eraser defects against the REAL compiled wasm
 * kernel; only the viewport host is faked.
 */
import { readFile } from 'node:fs/promises'
import { resolve } from 'node:path'
import { fileURLToPath } from 'node:url'
import * as THREE from 'three'
import { beforeAll, describe, expect, it, vi } from 'vitest'
import init, { Scene } from '../wasm/pkg/wasm_api.js'
import type { Scene as WasmScene } from '../wasm/loader'
import { requiresPreview } from '../test/requiresPreview'
import { EraserTool, type EraserHost } from './EraserTool'
import type { Snap } from './types'
import type { NodeRef, SelItem } from '../panels/treeModel'
import type { Ray } from '../viewport/math'

const __dirname = fileURLToPath(new URL('.', import.meta.url))

beforeAll(async () => {
  await init({ module_or_path: await readFile(resolve(__dirname, '../wasm/pkg/wasm_api_bg.wasm')) })
})

const RAY: Ray = { origin: [0, 0, 5], direction: [0, 0, -1] }
const at = (x: number) => new Float64Array([1, 0, 0, x, 0, 1, 0, 0, 0, 0, 1, 0])

function box(scene: Scene, x0: number, x1: number): bigint {
  const sketch = scene.begin_sketch_on_plane(0, 0, 0, 0, 0, 1)
  const c: Array<[number, number]> = [[x0, 0], [x1, 0], [x1, 1], [x0, 1]]
  for (let i = 0; i < 4; i++) {
    const a = c[i]
    const b = c[(i + 1) % 4]
    scene.sketch_add_segment(sketch, a[0], a[1], 0, b[0], b[1], 0)
  }
  return scene.extrude_region(sketch, scene.sketch_regions(sketch)[0], 1)
}

/** Every edge of `object`, found by probing handles. */
function edgesOf(scene: Scene, object: bigint): bigint[] {
  const out: bigint[] = []
  for (let v = 1n; v < 8n; v += 2n) {
    for (let i = 1n; i < 600n; i++) {
      const e = (v << 32n) | i
      if (scene.edge_endpoints(object, e) !== undefined) out.push(e)
    }
  }
  return out
}

function makeTool(scene: Scene, crease = false) {
  let item: (x: number) => SelItem | null = () => null
  const selected: SelItem[] = []
  const host: EraserHost = {
    clickAt: (x) => item(x),
    sampleAt: (x) => {
      const i = item(x)
      return { pick: i === null ? null : { item: i, viaEdge: true }, solid: null }
    },
    resolveRef: () => null,
    select: (i) => { selected.push(i) },
    clearSelection: () => { selected.length = 0 },
    runDelete: vi.fn(),
    onCreaseCommit: vi.fn(),
  }
  const onToast = vi.fn()
  const tool = new EraserTool(scene as unknown as WasmScene, new THREE.Group(), host, onToast, () => crease)
  return { tool, host, onToast, selected, setItem: (fn: (x: number) => SelItem | null) => { item = fn } }
}

function press(tool: EraserTool, snap: Snap | null, x = 0) {
  tool.onPointerMove(snap, RAY)
  tool.onPointerScreenMove(x, 0)
  tool.onPointerDown(snap, RAY)
  tool.onPointerRawDown(x, 0)
}

function move(tool: EraserTool, snap: Snap | null, x: number) {
  tool.onPointerScreenMove(x, 0)
  tool.onPointerMove(snap, RAY)
}

const edgeSnap = (object: bigint, element: bigint): Snap => ({ x: 0, y: 0, z: 0, kind: 'edge', object, element, elementKind: 'edge' })

describe('EraserTool audit (real kernel)', () => {
  // D4
  it('says before the click that a group holding a locked member cannot be erased', () => {
    const scene = new Scene()
    const [a, b] = [box(scene, 0, 1), box(scene, 2, 3)]
    const group: NodeRef = { kind: 'group', id: scene.group_nodes(new Uint8Array([0, 0]), new BigUint64Array([a, b])) }
    scene.set_nodes_locked(new Uint8Array([0]), new BigUint64Array([b]), true)
    const t = makeTool(scene)
    t.setItem(() => group)
    t.tool.onPointerScreenMove(100, 0)
    expect(t.tool.hoverHint()).not.toBeNull()
  })

  // D5
  it('a stroke does not show a locked solid as about to be erased', () => {
    const scene = new Scene()
    const a = box(scene, 0, 1)
    scene.set_nodes_locked(new Uint8Array([0]), new BigUint64Array([a]), true)
    const t = makeTool(scene)
    t.setItem((x) => (x >= 40 ? { kind: 'object', id: a } : null))
    press(t.tool, null)
    move(t.tool, null, 60)
    expect(t.selected).toEqual([])
  })

  // D17
  it('counts a locked solid once when a crease drag leaves several of its edges alone', (ctx) => {
    requiresPreview(ctx, 'smooth')
    const scene = new Scene()
    const [locked, free] = [box(scene, 0, 1), box(scene, 2, 3)]
    const lockedEdges = edgesOf(scene, locked).slice(0, 3)
    const freeEdge = edgesOf(scene, free)[0]
    scene.set_nodes_locked(new Uint8Array([0]), new BigUint64Array([locked]), true)
    const t = makeTool(scene, true)
    t.tool.setCreaseModifier(true)
    press(t.tool, edgeSnap(locked, lockedEdges[0]))
    move(t.tool, edgeSnap(locked, lockedEdges[1]), 20)
    move(t.tool, edgeSnap(locked, lockedEdges[2]), 40)
    move(t.tool, edgeSnap(free, freeEdge), 60)
    t.tool.onPointerUp(null, RAY)
    const said = t.onToast.mock.calls.map((c) => String(c[0]))
    expect(said).toContain('1 locked item was left alone.')
  })

  // D15
  it('a crease drag that also crosses a soft rounded joint still creases the sharp edges', (ctx) => {
    requiresPreview(ctx, 'smooth')
    const scene = new Scene()
    const solid = box(scene, 0, 1)
    const mid = (e: bigint): number[] => {
      const q = scene.edge_endpoints(solid, e)!
      return [(q[0] + q[3]) / 2, (q[1] + q[4]) / 2, (q[2] + q[5]) / 2]
    }
    const near = (p: number[]) =>
      edgesOf(scene, solid).find((e) => Math.hypot(...mid(e).map((v, i) => v - p[i])) < 1e-6)!
    // Round the three edges meeting at one corner.
    scene.blend_edges(
      solid,
      JSON.stringify({
        edges: [[0.5, 0, 1], [0, 0.5, 1], [0, 0, 0.5]].map((p) => String(near(p))),
        profile: { kind: 'round', radius: 0.1, segments: 6 },
        corners: 'default',
      }),
    )
    const all = edgesOf(scene, solid)
    // A joint the app offers as an ordinary crease target, which the kernel refuses.
    const refused = all.find((e) => {
      if (scene.edge_smoothness(solid, e) !== 1) return false
      try {
        scene.set_crease(solid, BigUint64Array.from([e]), true).free()
        scene.scene_undo().free()
        return false
      } catch {
        return true
      }
    })
    const sharp = all.find((e) => {
      if (scene.edge_smoothness(solid, e) !== 0) return false
      const chain = scene.logical_edge(solid, e, true)
      try {
        return chain.edges().length > 0
      } finally {
        chain.free()
      }
    })!
    expect(sharp).toBeDefined()
    // A fix that makes every such joint creasable leaves nothing refused.
    if (refused === undefined) return
    const t = makeTool(scene, true)
    t.tool.setCreaseModifier(true)
    press(t.tool, edgeSnap(solid, sharp))
    move(t.tool, edgeSnap(solid, refused), 40)
    t.tool.onPointerUp(null, RAY)
    expect(scene.edge_is_creased(solid, sharp)).toBe(true)
  })

  // D11
  it('the sharp-edge reach on a stretched placement is the on-screen snap radius', () => {
    const scene = new Scene()
    scene.make_component(new Uint8Array([0]), new BigUint64Array([box(scene, 0, 1)]))
    const [instance] = [...scene.instance_ids()]
    scene.transform_instance(instance, new Float64Array([20, 0, 0, 0, 0, 20, 0, 0, 0, 0, 1, 0]))
    // Looking down on the 20 x 20 top face, 4 units in from the nearest edge,
    // with a reach of 0.3 units (asked as the viewport asks: face first).
    const face = scene.pick_face(4, 10, 10, 0, 0, -1)!
    expect(face.instance()).toBe(instance)
    face.free()
    const hit = scene.pick_solid_edge(4, 10, 10, 0, 0, -1, 0.3)
    expect(hit).toBeUndefined()
  })
})
