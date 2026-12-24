/**
 * Shift is needed to type an inch mark. While a length is being typed to
 * resize the segment just drawn (clicked or typed chain), it must not take
 * an axis lock and close the retype window, or Enter chains a new segment
 * instead of resizing.
 */
import { describe, it, expect, vi } from 'vitest'
import * as THREE from 'three'
import { LineTool } from './LineTool'
import type { Snap } from './types'
import type { Scene as WasmScene } from '../wasm/loader'
import type { Ray } from '../viewport/math'
import { draftMock } from './draftMock'

const rayThrough = (x: number, y: number): Ray => ({ origin: [x, y, 5], direction: [0, 0, -1] })
const ground = (x: number, y: number): Snap => ({ x, y, z: 0, kind: 'ground' })

function makeScene(): WasmScene {
  const dm = draftMock()
  let gen = 1n
  const baseEnd = dm.members.draft_end as unknown as (d: bigint) => string
  return {
    ...dm.members,
    history_generation: vi.fn(() => gen),
    draft_end: vi.fn((d: bigint) => { const r = baseEnd(d); gen += 1n; return r }),
    scene_undo: vi.fn(() => { gen += 1n; return { free: vi.fn() } }),
    scene_redo: vi.fn(() => { gen += 1n; return { free: vi.fn() } }),
    pick_face: vi.fn(() => undefined),
    pick_sketch: vi.fn(() => undefined),
    sketch_plane: vi.fn(() => new Float64Array([0, 0, 0, 0, 0, 1])),
    node_parent: vi.fn(() => undefined),
    axes: vi.fn(() => new Float64Array([0, 0, 0, 1, 0, 0, 0, 1, 0, 0, 0, 1])),
    clear_transient_segments: vi.fn(),
    add_transient_segment: vi.fn(),
  } as unknown as WasmScene
}

const segs = (scene: WasmScene) =>
  (scene.draft_add_segment as ReturnType<typeof vi.fn>).mock.calls.map((c) => [c[1], c[2], c[4], c[5]] as number[])

describe('LineTool: Shift for a quote mark while typing a resize length', () => {
  it('resizes the typed segment instead of chaining a second one', () => {
    const scene = makeScene()
    const tool = new LineTool(scene, new THREE.Group(), vi.fn(), vi.fn(), vi.fn(), vi.fn())
    // The host replays the hover after every captured key.
    const hover = () => tool.onPointerMove(ground(1, 0), rayThrough(1, 0))
    const key = (k: string) => { tool.onKey({ key: k } as KeyboardEvent); hover() }

    hover()
    tool.onPointerDown(ground(0, 0), rayThrough(0, 0))
    hover()
    for (const c of "10'") key(c)
    key('Enter')
    expect(segs(scene)).toHaveLength(1)

    for (const c of "12'6") key(c)
    tool.setShiftHeld(true)
    key('Shift') // the host routes the bare Shift keydown to onKey too
    key('"')
    tool.setShiftHeld(false)
    key('Enter')

    expect(scene.scene_undo).toHaveBeenCalledTimes(1)
    const last = segs(scene).at(-1)!
    expect(last[0]).toBeCloseTo(0, 9)
    expect(last[2]).toBeCloseTo(150 * 0.0254, 9)
  })
})
