/**
 * Held Line segments (duplicate-draw-twin): the document becoming busy while
 * the chain is anchored with its retype window open and nothing typed.
 * busyCancels() returns false there, so the chain stays alive; the drop at
 * busy must not leave a chain that can still make a twin.
 */
import { describe, it, expect, vi } from 'vitest'
import * as THREE from 'three'
import { LineTool } from './LineTool'
import type { Snap } from './types'
import type { Scene as WasmScene } from '../wasm/loader'
import type { Ray } from '../viewport/math'
import { draftMock } from './draftMock'

const rayAt = (x: number, y: number): Ray => ({ origin: [x, y, 5], direction: [0, 0, -1] })
const snap = (x: number, y: number, z = 0): Snap => ({ x, y, z, kind: 'ground' })
const key = (k: string) => ({ key: k, repeat: false, preventDefault: () => { /* no-op */ } }) as unknown as KeyboardEvent

/** A scene whose history generation moves on every `draft_end` except while
 *  `held` is on, unless the draft was flagged to twin (the wasm redraws an
 *  unchanged flagged draft as a twin, which records one step). */
function makeScene(enforcePlane = false) {
  const dm = draftMock({ enforcePlane })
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
  return { scene: scene as unknown as WasmScene, log: dm.log, gen: () => gen, setHeld: (on: boolean) => { held = on } }
}

function makeTool(scene: WasmScene) {
  const onToast = vi.fn()
  const tool = new LineTool(scene, new THREE.Group(), vi.fn(), onToast, vi.fn(), vi.fn())
  return { tool, onToast }
}

const click = (tool: LineTool, x: number, y: number) => {
  tool.onPointerMove(snap(x, y), rayAt(x, y))
  tool.onPointerDown(snap(x, y), rayAt(x, y))
}
const flag = (scene: WasmScene) => scene.draft_twin_if_unchanged as ReturnType<typeof vi.fn>

/** What Viewport.cancelForBusy does with the active tool. */
function busyCancel(tool: LineTool): void {
  const wants = tool.busyCancels !== undefined ? tool.busyCancels() : tool.gestureInFlight()
  if (wants) tool.cancel()
}

const seg1: [number, number, number, number, number, number] = [0, 0, 0, 1, 0, 0]
const count = (log: ReturnType<typeof makeScene>['log'], s: number[]) =>
  log.segments.filter((x) => x.join() === s.join()).length

describe('LineTool — busy with the retype window open keeps the chain, but not a twin', () => {
  it('a chain that drew a new segment makes no twin from retraced segments after busy', () => {
    const { scene, setHeld } = makeScene()
    const { tool } = makeTool(scene)
    click(tool, 0, 0)
    setHeld(false)
    click(tool, 1, 0) // new: recorded
    setHeld(true)
    expect(tool.busyCancels()).toBe(false) // window open, nothing typed: chain survives
    busyCancel(tool)
    click(tool, 1, 1) // retraced: held
    tool.onKey(key('Escape'))
    expect(flag(scene)).not.toHaveBeenCalled()
  })

  it('a retraced chain open when busy begins makes no twin from later retraced segments', () => {
    const { scene } = makeScene()
    const { tool } = makeTool(scene)
    click(tool, 0, 0)
    click(tool, 1, 0) // held
    expect(tool.busyCancels()).toBe(false)
    busyCancel(tool)
    click(tool, 1, 1) // held
    click(tool, 0, 0) // held
    tool.onKey(key('Escape'))
    expect(flag(scene)).not.toHaveBeenCalled()
  })

  it('a length typed after busy does not bring the dropped held segments back', () => {
    const { scene, log } = makeScene()
    const { tool } = makeTool(scene)
    click(tool, 0, 0)
    click(tool, 1, 0) // held
    click(tool, 1, 1) // held; window open on this segment
    expect(count(log, seg1)).toBe(1)
    expect(tool.busyCancels()).toBe(false)
    busyCancel(tool)
    for (const ch of '3') tool.onKey(key(ch))
    tool.onKey(key('Enter'))
    tool.onKey(key('Escape'))
    expect(count(log, seg1)).toBe(1) // not re-committed as part of a twin
  })
})
