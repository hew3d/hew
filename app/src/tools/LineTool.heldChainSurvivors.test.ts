/**
 * Held Line chain (duplicate-draw-twin D6): review survivors M1, M2, M3, M5.
 * Each test pins the intended behavior and fails on the current tool.
 */
import { describe, it, expect, vi } from 'vitest'
import * as THREE from 'three'
import { LineTool } from './LineTool'
import type { Snap } from './types'
import type { Scene as WasmScene } from '../wasm/loader'
import type { Ray } from '../viewport/math'
import { draftMock, type DraftMockOpts } from './draftMock'

const rayAt = (x: number, y: number): Ray => ({ origin: [x, y, 5], direction: [0, 0, -1] })
const snap = (x: number, y: number, z = 0): Snap => ({ x, y, z, kind: 'ground' })
const key = (k: string) => ({ key: k, repeat: false, preventDefault: () => { /* no-op */ } }) as unknown as KeyboardEvent

function makeScene(opts: DraftMockOpts = {}) {
  const dm = draftMock(opts)
  let gen = 1n
  let held = true
  let twin = false
  const scene = {
    axes: vi.fn(() => new Float64Array([0, 0, 0, 1, 0, 0, 0, 1, 0, 0, 0, 1])),
    pick_face: vi.fn(() => undefined),
    pick_sketch: vi.fn(() => undefined),
    sketch_plane: vi.fn(() => new Float64Array([0, 0, 0, 0, 0, 1])),
    ...dm.members,
    history_generation: vi.fn(() => gen),
    draft_twin_if_unchanged: vi.fn((d: bigint) => { twin = true; dm.members.draft_twin_if_unchanged(d) }),
    draft_end: vi.fn((d: bigint) => {
      const r = dm.members.draft_end(d)
      if (!held || twin) gen += 1n
      twin = false
      return r
    }),
    scene_undo: vi.fn(() => { gen += 1n; return { free: vi.fn() } }),
    scene_redo: vi.fn(() => { gen += 1n; return { free: vi.fn() } }),
    clear_transient_segments: vi.fn(),
    add_transient_segment: vi.fn(),
  }
  return { scene: scene as unknown as WasmScene, log: dm.log, setHeld: (on: boolean) => { held = on } }
}

function makeTool(scene: WasmScene) {
  const tool = new LineTool(scene, new THREE.Group(), vi.fn(), vi.fn(), vi.fn(), vi.fn())
  return tool
}

const click = (tool: LineTool, x: number, y: number) => {
  tool.onPointerMove(snap(x, y), rayAt(x, y))
  tool.onPointerDown(snap(x, y), rayAt(x, y))
}
const typeLen = (tool: LineTool, s: string) => {
  for (const ch of s) tool.onKey(key(ch))
  tool.onKey(key('Enter'))
}
const flag = (scene: WasmScene) => scene.draft_twin_if_unchanged as ReturnType<typeof vi.fn>
const undo = (scene: WasmScene) => scene.scene_undo as ReturnType<typeof vi.fn>

describe('LineTool held chain survivors', () => {
  it('M1: retyping the only recorded segment into a duplicate makes a twin at chain end', () => {
    const { scene, log, setHeld } = makeScene()
    const tool = makeTool(scene)
    click(tool, 0, 0)
    setHeld(false)
    click(tool, 3, 0) // records
    setHeld(true) // the retyped 0..2 retraces an existing edge: records nothing
    typeLen(tool, '2')
    expect(undo(scene)).toHaveBeenCalledTimes(1)
    tool.onKey(key('Escape'))
    expect(flag(scene)).toHaveBeenCalledTimes(1)
    expect(log.segments.slice(-1)).toEqual([[0, 0, 0, 2, 0, 0]])
  })

  it('M2: an undo mid-chain does not let a later held segment twin alone beside real geometry', () => {
    const { scene, setHeld } = makeScene()
    const tool = makeTool(scene)
    click(tool, 0, 0)
    setHeld(false)
    click(tool, 1, 0)
    click(tool, 2, 0)
    tool.onHistoryChanged() // Ctrl+Z removed the last segment; the chain stays anchored
    setHeld(true)
    click(tool, 1, 0) // held
    tool.onKey(key('Escape'))
    expect(flag(scene)).not.toHaveBeenCalled()
  })

  it('M3: a refused retype on a held segment does not lose held segments', () => {
    // segments 0 and 1 are the clicks; 2 is the refused retype recommit
    const { scene, log } = makeScene({ failSegmentAt: (n) => (n === 2 ? new Error('Refused') : null) })
    const tool = makeTool(scene)
    click(tool, 0, 0)
    click(tool, 1, 0) // held
    click(tool, 1, 1) // held
    typeLen(tool, '0.5') // refused
    tool.onKey(key('Escape'))
    expect(flag(scene)).toHaveBeenCalledTimes(1)
    expect(log.segments).toHaveLength(4) // two clicks + the twin's two
    expect(log.segments.slice(-2)).toEqual([[0, 0, 0, 1, 0, 0], [1, 0, 0, 1, 1, 0]])
  })

  it('M5: a held recommit that records nothing leaves no step for a second typed length to undo', () => {
    const { scene, setHeld } = makeScene()
    const tool = makeTool(scene)
    click(tool, 0, 0)
    click(tool, 1, 0) // held
    setHeld(false)
    click(tool, 3, 0) // records
    setHeld(true)
    typeLen(tool, '1') // retype of the recorded segment: undoes it, recommit is held
    expect(undo(scene)).toHaveBeenCalledTimes(1)
    typeLen(tool, '2') // nothing of the chain's own is on the undo stack now
    expect(undo(scene)).toHaveBeenCalledTimes(1)
  })
})
