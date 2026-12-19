/**
 * Held Line segments (duplicate-draw-twin): two ends of a held chain that
 * LineTool.heldChain.test.ts does not drive.
 *  - A dragged held segment, released with the pointer still, inside an edit
 *    context: the tool must read as armed so Escape reaches it and flushes
 *    the twin before the host pops the context (hasArmedGesture).
 *  - The document becoming busy: the Viewport's `cancelForBusy` calls
 *    `tool.cancel()` only when `busyCancels()` (else `gestureInFlight()`) is
 *    true; nothing may be committed into a held document (lost-actions D26),
 *    so held segments are dropped, never flushed.
 *  - A tool change still flushes the twin (guard).
 */
import { describe, it, expect, vi } from 'vitest'
import * as THREE from 'three'
import { LineTool } from './LineTool'
import type { Snap } from './types'
import type { Scene as WasmScene } from '../wasm/loader'
import type { Ray } from '../viewport/math'
import { draftMock } from './draftMock'
import { toolHasArmedGesture } from './types'

const rayAt = (x: number, y: number): Ray => ({ origin: [x, y, 5], direction: [0, 0, -1] })
const snap = (x: number, y: number, z = 0): Snap => ({ x, y, z, kind: 'ground' })
const key = (k: string) => ({ key: k, repeat: false, preventDefault: () => { /* no-op */ } }) as unknown as KeyboardEvent

function makeScene(opts: { facePick?: boolean } = {}) {
  const dm = draftMock()
  let gen = 1n
  let twin = false
  const scene = {
    axes: vi.fn(() => new Float64Array([0, 0, 0, 1, 0, 0, 0, 1, 0, 0, 0, 1])),
    // A pick on the entered object's top face (z=1), so an object context
    // accepts the clicks; the face plane/normal are the ground-parallel top.
    pick_face: vi.fn(() => (opts.facePick ? { object: () => 7n, face: () => 3n, depth: () => 1, instance: () => undefined, free: vi.fn() } : undefined)),
    node_parent: vi.fn(() => undefined),
    face_normal: vi.fn(() => new Float64Array([0, 0, 1])),
    face_plane: vi.fn(() => new Float64Array([0, 0, 1, 0, 0, 1])),
    pick_sketch: vi.fn(() => undefined),
    sketch_plane: vi.fn(() => new Float64Array([0, 0, 0, 0, 0, 1])),
    ...dm.members,
    history_generation: vi.fn(() => gen),
    draft_twin_if_unchanged: vi.fn((d: bigint) => { twin = true; dm.members.draft_twin_if_unchanged(d) }),
    draft_end: vi.fn((d: bigint) => {
      const r = dm.members.draft_end(d)
      if (twin) gen += 1n // every segment is held (retraces); only a flagged twin records
      twin = false
      return r
    }),
    scene_undo: vi.fn(() => { gen += 1n; return { free: vi.fn() } }),
    scene_redo: vi.fn(() => { gen += 1n; return { free: vi.fn() } }),
    clear_transient_segments: vi.fn(),
    add_transient_segment: vi.fn(),
  }
  return { scene: scene as unknown as WasmScene, log: dm.log }
}

function makeTool(scene: WasmScene) {
  return new LineTool(scene, new THREE.Group(), vi.fn(), vi.fn(), vi.fn(), vi.fn())
}

const click = (tool: LineTool, x: number, y: number) => {
  tool.onPointerMove(snap(x, y), rayAt(x, y))
  tool.onPointerDown(snap(x, y), rayAt(x, y))
}
const flag = (scene: WasmScene) => scene.draft_twin_if_unchanged as ReturnType<typeof vi.fn>

/** What Viewport.cancelForBusy does with the active tool (busyHasGestureToCancel). */
function busyCancel(tool: LineTool): void {
  const wants = tool.busyCancels !== undefined ? tool.busyCancels() : tool.gestureInFlight()
  if (wants) tool.cancel()
}

/** Every draft call that opens, ends or flags a draft. */
function draftCalls(scene: WasmScene, log: ReturnType<typeof makeScene>['log']): number {
  const s = scene as unknown as Record<string, ReturnType<typeof vi.fn>>
  return log.begins.length + s.draft_end.mock.calls.length + flag(scene).mock.calls.length
}

describe('LineTool — Escape after a dragged held segment inside an edit context', () => {
  it('reads as armed, and Escape through the tool flushes the flagged twin', () => {
    const { scene, log } = makeScene({ facePick: true })
    const tool = makeTool(scene)
    tool.setEditContext({ kind: 'object', id: 7n })
    // Drag along an existing edge: press at the start, release at the far end.
    const fsnap = (x: number, y: number): Snap => ({ x, y, z: 1, kind: 'face' })
    tool.onPointerMove(fsnap(0, 0), rayAt(0, 0))
    tool.onPointerDown(fsnap(0, 0), rayAt(0, 0))
    tool.onPointerMove(fsnap(1, 0), rayAt(1, 0))
    tool.onPointerDown(fsnap(1, 0), rayAt(1, 0))
    tool.onDragCommitted()
    expect(flag(scene)).not.toHaveBeenCalled()
    // The pointer stays still: the chain waits only for its retype window.
    expect(tool.hasArmedGesture()).toBe(true)
    expect(toolHasArmedGesture(tool)).toBe(true)
    const begins = log.begins.length
    tool.onKey(key('Escape'))
    expect(flag(scene)).toHaveBeenCalledTimes(1)
    expect(log.begins).toHaveLength(begins + 1)
    expect(log.segments.slice(-1)).toEqual([[0, 0, 1, 1, 0, 1]])
  })
})

describe('LineTool — the document becoming busy drops held segments', () => {
  it('an anchored held chain at busy makes no draft call, and the later cancel commits nothing', () => {
    const { scene, log } = makeScene()
    const tool = makeTool(scene)
    click(tool, 0, 0)
    click(tool, 1, 0) // held
    tool.onPointerScreenMove(100, 100)
    click(tool, 1, 1) // held, anchored
    // The pointer moves on: the retype window closes (while it is open and
    // nothing is typed, busyCancels() is false and cancel() is not reached).
    tool.onPointerScreenMove(400, 400)
    tool.onPointerMove(snap(3, 3), rayAt(3, 3))
    expect(tool.busyCancels()).toBe(true) // the busy path reaches cancel()
    const before = draftCalls(scene, log)
    busyCancel(tool)
    expect(draftCalls(scene, log)).toBe(before)
    expect(flag(scene)).not.toHaveBeenCalled()
    // Nothing left to flush when the tool is later changed.
    tool.cancel()
    expect(flag(scene)).not.toHaveBeenCalled()
    expect(draftCalls(scene, log)).toBe(before)
  })
})

describe('LineTool — a tool change with a held chain still flushes a twin (guard)', () => {
  it('cancel() commits the held segments as one flagged draft', () => {
    const { scene, log } = makeScene()
    const tool = makeTool(scene)
    click(tool, 0, 0)
    click(tool, 1, 0)
    click(tool, 1, 1)
    tool.cancel()
    expect(flag(scene)).toHaveBeenCalledTimes(1)
    expect(log.segments.slice(-2)).toEqual([[0, 0, 0, 1, 0, 0], [1, 0, 0, 1, 1, 0]])
  })
})
