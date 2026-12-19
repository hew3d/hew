/**
 * Held Line segments (duplicate-draw-twin D6): the chain ends that
 * LineTool.test.ts does not drive. A segment whose draft records no history
 * step is held; a chain that ends with every segment held commits them as ONE
 * draft flagged to twin. Here: a tool change ends the chain, a re-home drops
 * what was held on the plane it left, and a Ctrl/Cmd-tap (detached) chain
 * retracing its own drawing is held like any other.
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

describe('LineTool — a held chain ends with the tool', () => {
  it('a tool change (cancel) commits the held segments as one flagged draft and one step', () => {
    const { scene, log, gen } = makeScene()
    const { tool } = makeTool(scene)
    click(tool, 0, 0)
    click(tool, 1, 0)
    click(tool, 1, 1)
    expect(flag(scene)).not.toHaveBeenCalled()
    expect(gen()).toBe(1n)
    tool.cancel() // what ToolController.setTool does to the outgoing tool
    expect(flag(scene)).toHaveBeenCalledTimes(1)
    expect(log.begins).toHaveLength(3) // two click drafts + the twin draft
    expect(log.segments.slice(-2)).toEqual([[0, 0, 0, 1, 0, 0], [1, 0, 0, 1, 1, 0]])
    expect(gen()).toBe(2n)
  })

  it('a cancel with nothing held, or after a recorded segment, commits no twin', () => {
    const a = makeScene()
    const t1 = makeTool(a.scene).tool
    t1.cancel()
    expect(flag(a.scene)).not.toHaveBeenCalled()

    const b = makeScene()
    const t2 = makeTool(b.scene).tool
    click(t2, 0, 0)
    click(t2, 1, 0) // held
    b.setHeld(false)
    click(t2, 1, 1) // records
    t2.cancel()
    expect(flag(b.scene)).not.toHaveBeenCalled()
    expect(b.log.begins).toHaveLength(2)
  })

  it('a new or loaded document drops the held segments instead of committing them', () => {
    const { scene, log } = makeScene()
    const { tool } = makeTool(scene)
    click(tool, 0, 0)
    click(tool, 1, 0)
    tool.onDocumentReset()
    expect(flag(scene)).not.toHaveBeenCalled()
    expect(log.begins).toHaveLength(1)
  })
})

describe('LineTool — a re-home drops the segments held on the plane it left', () => {
  it('only the segments held after the re-home are twinned, on the new plane', () => {
    const { scene, log } = makeScene(true)
    const { tool, onToast } = makeTool(scene)
    const ray: Ray = { origin: [0, 0, 5], direction: [0, 0, -1] }
    const at = (x: number, y: number, z: number): Snap => ({ x, y, z, kind: 'plane' })
    tool.onKey(key('ArrowRight')) // idle plane lock to the x = 2 wall
    tool.onPointerDown(at(2, 3, 4), ray)
    tool.onPointerDown(at(2, 3, 9), ray) // held, on the wall
    tool.onKey(key('ArrowRight'))
    tool.onPointerDown(at(7, 3, 9), ray) // leaves the wall: re-homed, held on the new plane
    expect(onToast).not.toHaveBeenCalled()
    expect(flag(scene)).not.toHaveBeenCalled()
    const clickBegins = log.begins.length
    tool.onKey(key('Escape'))
    expect(flag(scene)).toHaveBeenCalledTimes(1)
    expect(log.begins).toHaveLength(clickBegins + 1)
    // The twin lies on the re-homed plane, not the wall, and holds only the segment drawn there.
    expect(log.begins[clickBegins].args.slice(0, 6)).toEqual(log.begins[clickBegins - 1].args.slice(0, 6))
    expect(log.begins[clickBegins].args.slice(0, 6)).not.toEqual(log.begins[0].args.slice(0, 6))
    expect(log.segments.slice(-1)).toEqual([[2, 3, 9, 7, 3, 9]])
    expect(log.segments).toHaveLength(3)
  })

  it('held segments are not twinned when the re-home segment recorded a step', () => {
    const { scene, setHeld } = makeScene(true)
    const { tool } = makeTool(scene)
    const ray: Ray = { origin: [0, 0, 5], direction: [0, 0, -1] }
    const at = (x: number, y: number, z: number): Snap => ({ x, y, z, kind: 'plane' })
    tool.onKey(key('ArrowRight'))
    tool.onPointerDown(at(2, 3, 4), ray)
    tool.onPointerDown(at(2, 3, 9), ray) // held
    setHeld(false)
    tool.onKey(key('ArrowRight'))
    tool.onPointerDown(at(7, 3, 9), ray) // re-homed and records
    tool.onKey(key('Escape'))
    expect(flag(scene)).not.toHaveBeenCalled()
  })
})

describe('LineTool — a Ctrl/Cmd-tap (detached) chain retracing its own drawing is held', () => {
  it('ends as one flagged draft opened the way its click drafts were, one step', () => {
    const { scene, log, gen } = makeScene()
    const { tool } = makeTool(scene)
    tool.toggleDetached() // the Ctrl/Cmd tap: this chain latches Detached
    click(tool, 0, 0)
    click(tool, 1, 0)
    click(tool, 1, 1)
    expect(flag(scene)).not.toHaveBeenCalled()
    tool.onKey(key('Escape'))
    expect(flag(scene)).toHaveBeenCalledTimes(1)
    expect(log.begins).toHaveLength(3)
    expect(log.begins[2].kind).toBe(log.begins[1].kind)
    expect(log.begins[2].args).toEqual(log.begins[1].args)
    expect(log.segments.slice(-2)).toEqual([[0, 0, 0, 1, 0, 0], [1, 0, 0, 1, 1, 0]])
    expect(gen()).toBe(2n)
  })

  it('a click back on the chain\'s first point ends the held chain', () => {
    const { scene, log } = makeScene()
    const { tool } = makeTool(scene)
    tool.toggleDetached()
    click(tool, 0, 0)
    click(tool, 1, 0)
    click(tool, 1, 1)
    click(tool, 0, 0)
    expect(flag(scene)).toHaveBeenCalledTimes(1)
    expect(log.segments.slice(-3)).toEqual([[0, 0, 0, 1, 0, 0], [1, 0, 0, 1, 1, 0], [1, 1, 0, 0, 0, 0]])
    expect(tool.capturingInput()).toBe(false)
  })

  it('a typed length after a held segment drops it and draws the typed segment', () => {
    const { scene, log, setHeld } = makeScene()
    const { tool } = makeTool(scene)
    tool.toggleDetached()
    click(tool, 0, 0)
    click(tool, 1, 0) // held
    setHeld(false)
    for (const ch of '3') tool.onKey(key(ch))
    tool.onKey(key('Enter'))
    expect(scene.scene_undo).not.toHaveBeenCalled()
    expect(log.segments.slice(-1)).toEqual([[0, 0, 0, 3, 0, 0]])
    tool.onKey(key('Escape'))
    expect(flag(scene)).not.toHaveBeenCalled()
  })
})
