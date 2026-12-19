/**
 * EraserTool unit tests. Erasing runs in both builds: a click erases what a
 * Select click takes (a drawn line or shape, a guide, an annotation, or a
 * solid, through a face too), and a drag selects the lines, guides and
 * annotations it crosses, and the solids whose sharp edge or outline it
 * crosses, and erases it all in one undo step. The
 * crease half (Ctrl-click toggles a crease, a soft seam refuses) is the
 * Smooth preview's `eraser-crease` behavior: its tests are marked
 * `requiresPreview(ctx, 'smooth')`, and the "gated" block runs in both
 * builds against a tool whose gate is off.
 * A fake scene and host stand in for wasm and the viewport: the host's
 * `clickAt` and `sampleAt` answer from a function of the canvas pixel.
 */
import { describe, it, expect, vi } from 'vitest'
import * as THREE from 'three'
import { EraserTool, CLICK_SLOP_PX, MAX_SAMPLES_PER_EVENT, SAMPLE_STEP_PX, outlineCrossed, strokeErases, type EraserHost } from './EraserTool'
import { requiresPreview } from '../test/requiresPreview'
import type { Snap, StrokeSolid } from './types'
import type { NodeRef, SelItem } from '../panels/treeModel'
import type { Scene as WasmScene } from '../wasm/loader'
import type { Ray } from '../viewport/math'
import { planeUnitsMock, hexKey } from './planeUnitsMock'

const RAY: Ray = { origin: [0, 0, 5], direction: [0, 0, -1] }

const edgeSnap = (object: bigint, element: bigint, instance?: bigint): Snap => ({
  x: 0, y: 0, z: 0, kind: 'edge', object, element, elementKind: 'edge', instance,
})
const drawn = (key: string): NodeRef => ({ kind: 'draft-edge', id: 1n, ctx: '{"plane":[0,0,0,0,0,1]}', key })
const object = (id: bigint): NodeRef => ({ kind: 'object', id })
const guide = (id: bigint): SelItem => ({ kind: 'guide', id })
const annotation = (id: bigint): SelItem => ({ kind: 'annotation', id })
const region = (): NodeRef => ({ kind: 'draft-region', id: 2n, ctx: 'c', key: 'r' })

/** What the viewport answers at one pixel: what a Select click takes
 *  (null over nothing), whether a solid was taken through one of its sharp
 *  edges, and the solid the ray meets first. */
interface Probe { item: SelItem | null; viaEdge: boolean; solid: StrokeSolid | null }

/** A pick of `item`; a solid through one of its edges unless `face`. */
const at = (item: SelItem, face = false): Probe => ({ item, viaEdge: !face, solid: null })

/** Solid `key` seen at `depth` along the ray, which a click takes as `item`. */
const solidOf = (key: string, item: NodeRef | null, depth = 1): StrokeSolid => ({ key, depth, item })

/** A face of solid `key` under the pixel: a Select click takes `item`. */
const onFace = (key: string, item: NodeRef, depth = 1): Probe => ({ item, viaEdge: false, solid: solidOf(key, item, depth) })

interface EdgeInfo { smooth: number; group: bigint[]; ring?: bigint[]; creased?: boolean }

type PickFn = (x: number, y: number) => Probe | null

function makeTool(edges: Record<string, EdgeInfo> = {}, opts: { setCreaseThrows?: string; crease?: boolean } = {}) {
  const creased = new Map<string, boolean>()
  const setCreaseCalls: unknown[][] = []
  const scene = {
    edge_smoothness: (o: bigint, e: bigint) => edges[`${o}:${e}`]?.smooth ?? 0,
    logical_edge: (o: bigint, e: bigint, propagate: boolean) => {
      const info = edges[`${o}:${e}`]
      const ids = (propagate ? info?.ring : undefined) ?? info?.group ?? []
      return { edges: () => new BigUint64Array(ids), free: vi.fn() }
    },
    edge_is_creased: (o: bigint, e: bigint) => creased.get(`${o}:${e}`) ?? edges[`${o}:${e}`]?.creased ?? false,
    edge_endpoints: () => new Float64Array([0, 0, 0, 1, 0, 0]),
    plane_units_json: () => '{"units":[],"regions":[]}',
    set_crease: vi.fn((o: bigint, ids: BigUint64Array, on: boolean) => {
      setCreaseCalls.push([o, Array.from(ids), on])
      if (opts.setCreaseThrows !== undefined) throw new Error(opts.setCreaseThrows)
      for (const id of ids) creased.set(`${o}:${id}`, on)
      return {
        objects_touched: () => new BigUint64Array([o]),
        components_touched: () => new BigUint64Array(),
        instances_touched: () => new BigUint64Array(),
        free: vi.fn(),
      }
    }),
    history_bracket_open: vi.fn(),
    history_bracket_commit: vi.fn(() => true),
    history_bracket_abort: vi.fn(),
    // Nothing is locked (the lock tests below override these).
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
  }
  let ref: NodeRef | null = null
  let pick: PickFn = () => null
  const selection: SelItem[] = []
  const host: EraserHost = {
    clickAt: vi.fn((x: number, y: number) => pick(x, y)?.item ?? null),
    sampleAt: vi.fn((x: number, y: number) => {
      const p = pick(x, y)
      return { pick: p?.item == null ? null : { item: p.item, viaEdge: p.viaEdge }, solid: p?.solid ?? null }
    }),
    resolveRef: vi.fn(() => ref),
    select: vi.fn((item: SelItem) => { selection.push(item) }),
    clearSelection: vi.fn(() => { selection.length = 0 }),
    runDelete: vi.fn(),
    onCreaseCommit: vi.fn(),
  }
  const onToast = vi.fn()
  const tool = new EraserTool(
    scene as unknown as WasmScene, new THREE.Group(), host, onToast,
    opts.crease === undefined ? undefined : () => opts.crease === true,
  )
  return {
    tool, scene, host, onToast, setCreaseCalls, selection,
    /** What the crease half's fall-through resolves under the snap. */
    setRef: (r: NodeRef | null) => { ref = r },
    /** What a Select click takes at any pixel. */
    setPick: (p: Probe | null) => { pick = () => p },
    /** What a Select click takes, by pixel. */
    setPickFn: (fn: PickFn) => { pick = fn },
  }
}

type Made = ReturnType<typeof makeTool>

/** A click at (100, 100), released `dx` to the right, as the viewport sends
 *  it: the move, the press (`onPointerDown` before `onPointerRawDown`), the
 *  release. */
function click(tool: EraserTool, snap: Snap | null, opts: { ctrl?: boolean; dx?: number } = {}) {
  tool.setCreaseModifier(opts.ctrl === true)
  tool.onPointerMove(snap, RAY)
  tool.onPointerScreenMove(100, 100)
  tool.onPointerDown(snap, RAY)
  tool.onPointerRawDown(100, 100)
  if (opts.dx !== undefined) tool.onPointerScreenMove(100 + opts.dx, 100)
  tool.onPointerUp(snap, RAY)
}

/** Press at (x0, 0) and drag through each x in turn (no release). */
function dragThrough(t: Made, x0: number, xs: number[]) {
  t.tool.setCreaseModifier(false)
  t.tool.onPointerMove(null, RAY)
  t.tool.onPointerScreenMove(x0, 0)
  t.tool.onPointerDown(null, RAY)
  t.tool.onPointerRawDown(x0, 0)
  for (const x of xs) {
    t.tool.onPointerMove(null, RAY)
    t.tool.onPointerScreenMove(x, 0)
  }
}

/** Hover at (x, y) with no button down. */
function hover(t: Made, x = 100, y = 100, snap: Snap | null = null) {
  t.tool.onPointerMove(snap, RAY)
  t.tool.onPointerScreenMove(x, y)
}

/** A tool whose crease gate is forced on (the Smooth preview's behavior). */
const makeCreaseTool = (edges: Record<string, EdgeInfo> = {}, opts: { setCreaseThrows?: string } = {}) =>
  makeTool(edges, { ...opts, crease: true })

describe('EraserTool — a click', () => {
  it('erases a drawn line', () => {
    const t = makeTool()
    const ref = drawn('a')
    t.setPick(at(ref))
    click(t.tool, null)
    expect(t.host.runDelete).toHaveBeenCalledWith([ref], [], [])
  })

  it('erases a guide, and an annotation', () => {
    const t = makeTool()
    t.setPick(at(guide(4n)))
    click(t.tool, null)
    expect(t.host.runDelete).toHaveBeenLastCalledWith([], [4n], [])
    t.setPick(at(annotation(6n)))
    click(t.tool, null)
    expect(t.host.runDelete).toHaveBeenLastCalledWith([], [], [6n])
  })

  it('erases a solid through one of its edges, whatever its kind', () => {
    const t = makeTool()
    for (const item of [object(7n), { kind: 'group', id: 8n } as NodeRef, { kind: 'instance', id: 9n } as NodeRef]) {
      t.setPick(at(item))
      click(t.tool, null)
      expect(t.host.runDelete).toHaveBeenLastCalledWith([item], [], [])
    }
  })

  it('erases a solid through a face too, as Select and Delete do', () => {
    const t = makeTool({}, { crease: false })
    t.setPick(at(object(7n), true))
    hover(t)
    expect(t.tool.statusHint()).toBe('Click to erase this item.')
    click(t.tool, null)
    expect(t.host.runDelete).toHaveBeenCalledWith([object(7n)], [], [])
  })

  it('erases a whole shape from its inside, and a whole sketch', () => {
    const t = makeTool()
    t.setPick(at(region()))
    click(t.tool, null)
    expect(t.host.runDelete).toHaveBeenLastCalledWith([region()], [], [])
    const sketch: NodeRef = { kind: 'sketch', id: 3n }
    t.setPick(at(sketch))
    click(t.tool, null)
    expect(t.host.runDelete).toHaveBeenLastCalledWith([sketch], [], [])
  })

  it('says a click would erase what is under the cursor, whatever its kind', () => {
    const t = makeTool({}, { crease: false })
    const items: SelItem[] = [drawn('a'), guide(4n), annotation(6n), object(7n), { kind: 'group', id: 8n }, { kind: 'instance', id: 9n }, region()]
    for (const item of items) {
      t.setPick(at(item, true))
      hover(t)
      expect(t.tool.statusHint()).toBe('Click to erase this item.')
    }
    t.setPick(null)
    hover(t)
    expect(t.tool.statusHint()).toBe('Click an item to erase it. Drag across several to erase them all.')
  })

  it('drops an earlier selection on the press, without erasing it', () => {
    const t = makeTool()
    t.selection.push(object(3n))
    const ref = drawn('a')
    t.setPick(at(ref))
    click(t.tool, null)
    expect(t.host.clearSelection).toHaveBeenCalled()
    expect(t.host.runDelete).toHaveBeenCalledWith([ref], [], [])
  })

  it('a small wobble is still a click', () => {
    const t = makeTool()
    t.setPick(at(drawn('a')))
    click(t.tool, null, { dx: CLICK_SLOP_PX })
    expect(t.host.runDelete).toHaveBeenCalledOnce()
    expect(t.host.select).not.toHaveBeenCalled()
  })

  it('after an erase, asks again what is under the still cursor', () => {
    const t = makeTool({}, { crease: false })
    let gone = false
    t.setPickFn(() => (gone ? null : at(object(7n))))
    vi.mocked(t.host.runDelete).mockImplementation(() => { gone = true })
    click(t.tool, null)
    expect(t.host.runDelete).toHaveBeenCalledOnce()
    expect(t.tool.statusHint()).toBe('Click an item to erase it. Drag across several to erase them all.')
  })

  it('when the view moves under a still cursor, asks again what is there', () => {
    const t = makeTool({}, { crease: false })
    t.setPick(at(drawn('a')))
    hover(t)
    expect(t.tool.statusHint()).toBe('Click to erase this item.')
    t.setPick(null)
    t.tool.onViewChanged()
    expect(t.tool.statusHint()).toBe('Click an item to erase it. Drag across several to erase them all.')
  })

  it('a click opens no bracket of its own: the delete names the step', () => {
    const t = makeTool()
    t.setPick(at(object(7n)))
    click(t.tool, null)
    expect(t.scene.history_bracket_open).not.toHaveBeenCalled()
  })
})

describe('EraserTool — the hover highlight', () => {
  it('asks the viewport to highlight what a click would erase, and nothing while creasing', (ctx) => {
    requiresPreview(ctx, 'smooth')
    const t = makeCreaseTool()
    expect(t.tool.clickAcquire()?.select).toBe(true)
    t.tool.setCreaseModifier(true)
    expect(t.tool.clickAcquire()).toBeNull()
  })

  it('shows no inference: the highlight is its only cue, erasing or creasing', () => {
    const t = makeTool()
    expect(t.tool.hidesSnapCue()).toBe(true)
    t.tool.setCreaseModifier(true)
    expect(t.tool.hidesSnapCue()).toBe(true)
  })

})

describe('EraserTool — what a stroke takes where it passes', () => {
  it('lines, guides, annotations and solid edges, never a face, a shape or a sketch', () => {
    expect(strokeErases(drawn('a'), false)).toBe(true)
    expect(strokeErases(guide(1n), false)).toBe(true)
    expect(strokeErases(annotation(1n), false)).toBe(true)
    expect(strokeErases(object(1n), true)).toBe(true)
    expect(strokeErases(object(1n), false)).toBe(false)
    expect(strokeErases(region(), true)).toBe(false)
    expect(strokeErases({ kind: 'sketch', id: 1n }, true)).toBe(false)
  })

  it('an outline between two samples: onto or off a solid, or to another one, the nearer of the two', () => {
    const a = solidOf('1:', object(1n), 2)
    const b = solidOf('2:', object(2n), 5)
    expect(outlineCrossed(null, null)).toBeNull()
    expect(outlineCrossed(a, a)).toBeNull()
    expect(outlineCrossed(a, null)).toBe(a)
    expect(outlineCrossed(null, a)).toBe(a)
    expect(outlineCrossed(a, b)).toBe(a)
    expect(outlineCrossed(b, a)).toBe(a)
  })
})

describe('EraserTool — a drag', () => {
  it('selects what it touches and erases it all on release, as one undo step', () => {
    const t = makeTool()
    const [a, b] = [drawn('a'), drawn('b')]
    // a at 0, empty, a guide at 20, a line at 30, an annotation at 40, a solid's edge at 50.
    t.setPickFn((x) => {
      if (x < 4) return at(a)
      if (x >= 20 && x < 24) return at(guide(4n))
      if (x >= 30 && x < 34) return at(b)
      if (x >= 40 && x < 44) return at(annotation(6n))
      if (x >= 50 && x < 54) return at(object(7n))
      return null
    })
    dragThrough(t, 0, [12, 24, 36, 48, 60])
    expect(t.selection).toEqual([a, guide(4n), b, annotation(6n), object(7n)])
    t.tool.onPointerUp(null, RAY)
    expect(t.host.runDelete).toHaveBeenCalledOnce()
    expect(t.host.runDelete).toHaveBeenCalledWith([a, b, object(7n)], [4n], [6n])
    // One delete, which names its own Undo step as the Delete key's does.
    expect(t.scene.history_bracket_open).not.toHaveBeenCalled()
    expect(t.selection).toEqual([])
  })

  it('samples between pointer events, so a fast drag still catches a thin guide', () => {
    const t = makeTool()
    // A guide one sampling step wide, between two pointer events 200 px apart.
    t.setPickFn((x) => (x >= 101 && x < 101 + SAMPLE_STEP_PX ? at(guide(4n)) : null))
    dragThrough(t, 0, [200])
    t.tool.onPointerUp(null, RAY)
    expect(t.host.runDelete).toHaveBeenCalledWith([], [4n], [])
  })

  it('runs at most a fixed number of picks for one pointer event, however far it jumped', () => {
    const t = makeTool()
    dragThrough(t, 0, [10])
    vi.mocked(t.host.sampleAt).mockClear()
    t.tool.onPointerScreenMove(10 + 100 * SAMPLE_STEP_PX * MAX_SAMPLES_PER_EVENT, 0)
    expect(t.host.sampleAt).toHaveBeenCalledTimes(MAX_SAMPLES_PER_EVENT)
  })

  it('takes a solid only where it crosses an edge, never across a face', () => {
    const t = makeTool()
    const line = drawn('a')
    t.setPickFn((x) => {
      if (x >= 10 && x < 14) return at(line)
      if (x >= 20 && x < 30) return at(object(7n), true) // the face around the line
      return null
    })
    dragThrough(t, 0, [40])
    t.tool.onPointerUp(null, RAY)
    expect(t.host.runDelete).toHaveBeenCalledWith([line], [], [])
  })

  it('takes a shape only by the lines it crosses, never from its inside', () => {
    const t = makeTool()
    const line = drawn('a')
    t.setPickFn((x) => (x >= 10 && x < 14 ? at(line) : x >= 14 && x < 30 ? at(region()) : null))
    dragThrough(t, 0, [40])
    t.tool.onPointerUp(null, RAY)
    expect(t.host.runDelete).toHaveBeenCalledWith([line], [], [])
  })

  it('takes a solid whose outline it crosses, onto it or off it', () => {
    for (const [from, to] of [[0, 40], [40, 0]]) {
      const t = makeTool()
      // A sphere from 20 on: no sharp edge, only its outline.
      t.setPickFn((x) => (x >= 20 ? onFace('7:', object(7n)) : null))
      dragThrough(t, from, [to])
      t.tool.onPointerUp(null, RAY)
      expect(t.host.runDelete).toHaveBeenCalledWith([object(7n)], [], [])
    }
  })

  it('a stroke that stays on one solid crosses no outline, wherever it began', () => {
    const t = makeTool()
    const line = drawn('a')
    // The press is on the solid, and a line drawn on it at 20 does not hide its face.
    t.setPickFn((x) => (x >= 20 && x < 24 ? { ...onFace('7:', object(7n)), item: line, viaEdge: false } : onFace('7:', object(7n))))
    dragThrough(t, 0, [40])
    t.tool.onPointerUp(null, RAY)
    expect(t.host.runDelete).toHaveBeenCalledWith([line], [], [])
  })

  it('from one solid onto one behind it, takes only the nearer one', () => {
    const t = makeTool()
    t.setPickFn((x) => (x < 20 ? onFace('7:', object(7n), 2) : onFace('8:', object(8n), 9)))
    dragThrough(t, 0, [40])
    t.tool.onPointerUp(null, RAY)
    expect(t.host.runDelete).toHaveBeenCalledWith([object(7n)], [], [])
  })

  it('an outline of a solid outside the editing context takes nothing', () => {
    const t = makeTool()
    t.setPickFn((x) => (x >= 20 ? { item: null, viaEdge: false, solid: solidOf('7:', null) } : null))
    dragThrough(t, 0, [40])
    t.tool.onPointerUp(null, RAY)
    expect(t.host.runDelete).not.toHaveBeenCalled()
  })

  it('counts the press as the first thing swept over', () => {
    const t = makeTool()
    const line = drawn('a')
    t.setPickFn((x) => (x === 0 ? at(line) : null))
    dragThrough(t, 0, [40])
    t.tool.onPointerUp(null, RAY)
    expect(t.host.runDelete).toHaveBeenCalledWith([line], [], [])
  })

  it('a drag over nothing erases nothing', () => {
    const t = makeTool()
    dragThrough(t, 0, [40])
    t.tool.onPointerUp(null, RAY)
    expect(t.host.runDelete).not.toHaveBeenCalled()
  })

  it('Escape drops what the drag touched so far, and the drag carries on from there', () => {
    const t = makeTool()
    const [a, b] = [drawn('a'), drawn('b')]
    t.setPickFn((x) => (x < 4 ? at(a) : x >= 60 && x < 64 ? at(b) : null))
    dragThrough(t, 0, [40])
    expect(t.selection).toEqual([a])
    t.tool.onKey({ key: 'Escape' } as KeyboardEvent)
    expect(t.selection).toEqual([])
    expect(t.tool.hasArmedGesture()).toBe(true)
    // Back over `a` is not sampled again: the drag resumes where the pointer is.
    t.tool.onPointerScreenMove(80, 0)
    t.tool.onPointerUp(null, RAY)
    expect(t.host.runDelete).toHaveBeenCalledWith([b], [], [])
  })

  it('Escape during a click: the release erases nothing', () => {
    const t = makeTool()
    t.setPick(at(drawn('a')))
    t.tool.onPointerScreenMove(100, 100)
    t.tool.onPointerDown(null, RAY)
    t.tool.onPointerRawDown(100, 100)
    t.tool.onKey({ key: 'Escape' } as KeyboardEvent)
    t.tool.onPointerUp(null, RAY)
    expect(t.host.runDelete).not.toHaveBeenCalled()
  })

  it('an undo or redo during a drag abandons it: nothing is erased, and it is deselected', () => {
    const t = makeTool()
    t.setPickFn((x) => (x < 4 ? at(drawn('a')) : null))
    dragThrough(t, 0, [40])
    t.tool.onHistoryChanged()
    expect(t.selection).toEqual([])
    t.tool.onPointerUp(null, RAY)
    expect(t.host.runDelete).not.toHaveBeenCalled()
  })

  it('a tool change during a drag abandons it; with no drag it leaves the selection alone', () => {
    const t = makeTool()
    t.selection.push(object(3n))
    t.tool.cancel()
    expect(t.host.clearSelection).not.toHaveBeenCalled()
    t.setPickFn((x) => (x < 4 ? at(drawn('a')) : null))
    dragThrough(t, 0, [40])
    t.tool.cancel()
    expect(t.selection).toEqual([])
    t.tool.onPointerUp(null, RAY)
    expect(t.host.runDelete).not.toHaveBeenCalled()
  })
})

describe('EraserTool — with the crease half gated off (production, or Smooth switched off)', () => {
  it('Ctrl is ignored: Ctrl-click erases a solid through its edge like a plain click, and creases nothing', () => {
    const t = makeTool({ '7:5': { smooth: 0, group: [5n] } }, { crease: false })
    t.setPick(at(object(7n)))
    click(t.tool, edgeSnap(7n, 5n), { ctrl: true })
    expect(t.host.runDelete).toHaveBeenCalledWith([object(7n)], [], [])
    expect(t.scene.set_crease).not.toHaveBeenCalled()
    expect(t.host.onCreaseCommit).not.toHaveBeenCalled()
    expect(t.onToast).not.toHaveBeenCalled()
  })

  it('Ctrl is ignored: Ctrl-click erases a drawn line like a plain click', () => {
    const t = makeTool({}, { crease: false })
    const ref = drawn('a')
    t.setPick(at(ref))
    click(t.tool, null, { ctrl: true })
    expect(t.host.runDelete).toHaveBeenCalledWith([ref], [], [])
  })

  it('a Ctrl drag erases what it crosses, as a plain drag does', () => {
    const t = makeTool({ '7:5': { smooth: 0, group: [5n] } }, { crease: false })
    const line = drawn('a')
    t.setPickFn((x) => (x < 4 ? at(line) : x >= 20 && x < 24 ? at(object(7n)) : null))
    t.tool.setCreaseModifier(true)
    t.tool.onPointerScreenMove(0, 0)
    t.tool.onPointerDown(edgeSnap(7n, 5n), RAY)
    t.tool.onPointerRawDown(0, 0)
    t.tool.onPointerMove(edgeSnap(7n, 5n), RAY)
    t.tool.onPointerScreenMove(40, 0)
    t.tool.onPointerUp(null, RAY)
    expect(t.host.runDelete).toHaveBeenCalledWith([line, object(7n)], [], [])
    expect(t.scene.set_crease).not.toHaveBeenCalled()
  })

  it('offers no hover highlight change on Ctrl: it still erases', () => {
    const t = makeTool({}, { crease: false })
    t.tool.setCreaseModifier(true)
    expect(t.tool.clickAcquire()).not.toBeNull()
  })

  it('every status hint is free of crease and Smooth words', () => {
    const t = makeTool(
      { '7:5': { smooth: 0, group: [5n] }, '7:6': { smooth: 2, group: [] }, '7:7': { smooth: 1, group: [] } },
      { crease: false },
    )
    const hints: string[] = [t.tool.statusHint()]
    const picks: Array<Probe | null> = [
      null, at(drawn('a')), at(guide(4n)), at(annotation(6n)), at(object(7n)), at(object(7n), true),
      at({ kind: 'instance', id: 9n }), at(region()),
    ]
    for (const p of picks) {
      for (const ctrl of [false, true]) {
        t.tool.setCreaseModifier(ctrl)
        t.setPick(p)
        for (const e of [5n, 6n, 7n]) {
          hover(t, 100, 100, edgeSnap(7n, e))
          hints.push(t.tool.statusHint())
        }
      }
    }
    for (const h of hints) expect(h, h).not.toMatch(/crease|smooth|ctrl|cmd/i)
  })
})

describe('EraserTool — the crease half', () => {
  it('a face hint also offers the modifier', (ctx) => {
    requiresPreview(ctx, 'smooth')
    const t = makeCreaseTool()
    t.setPick(at(object(7n), true))
    hover(t)
    expect(t.tool.statusHint()).toContain('Click to erase this item.')
    expect(t.tool.statusHint()).toContain('-click an edge of a solid to crease it.')
  })

  it('Ctrl going down or up under a still cursor switches at once between erasing and creasing', (ctx) => {
    requiresPreview(ctx, 'smooth')
    const t = makeCreaseTool()
    t.setPick(at(object(7n)))
    hover(t)
    expect(t.tool.statusHint()).toContain('Click to erase this item.')
    expect(t.tool.clickAcquire()).not.toBeNull()
    t.tool.setCreaseModifier(true)
    // Nothing to erase is highlighted, and nothing to crease is claimed
    // until the pointer moves.
    expect(t.tool.clickAcquire()).toBeNull()
    expect(t.tool.statusHint()).toContain('-click an edge of a solid to crease it.')
    expect(t.tool.statusHint()).not.toContain('Click to erase this item.')
    t.tool.setCreaseModifier(false)
    expect(t.tool.clickAcquire()).not.toBeNull()
    expect(t.tool.statusHint()).toContain('Click to erase this item.')
  })

  it('Ctrl going down or up during a press: the release picks again for the half that is live now', (ctx) => {
    requiresPreview(ctx, 'smooth')
    const t = makeCreaseTool({ '7:5': { smooth: 0, group: [5n] } })
    // Pressed to erase over nothing, Ctrl goes down before the release.
    hover(t)
    t.tool.onPointerDown(null, RAY)
    t.tool.onPointerRawDown(100, 100)
    t.tool.setCreaseModifier(true)
    expect(t.tool.clickAcquire()).not.toBeNull()
    t.tool.onPointerUp(null, RAY)
    expect(t.tool.clickAcquire()).toBeNull()
    expect(t.tool.statusHint()).toContain('-click an edge of a solid to crease it.')
    // Pressed to crease over a solid edge, Ctrl goes up before the release.
    t.setPick(at(drawn('a')))
    t.tool.onPointerMove(edgeSnap(7n, 5n), RAY)
    t.tool.onPointerDown(edgeSnap(7n, 5n), RAY)
    t.tool.onPointerRawDown(100, 100)
    expect(t.tool.statusHint()).toBe('Crease: keeps this edge sharp under Smooth')
    t.tool.setCreaseModifier(false)
    t.tool.onPointerScreenMove(100 + CLICK_SLOP_PX + 10, 100)
    t.tool.onPointerUp(edgeSnap(7n, 5n), RAY)
    expect(t.tool.clickAcquire()).not.toBeNull()
    expect(t.tool.statusHint()).toContain('Click to erase this item.')
  })

  it('a plain click on a solid edge erases the solid; Ctrl-click creases it instead', (ctx) => {
    requiresPreview(ctx, 'smooth')
    const t = makeCreaseTool({ '7:5': { smooth: 0, group: [5n, 6n] } })
    t.setPick(at(object(7n)))
    click(t.tool, edgeSnap(7n, 5n), { ctrl: true })
    expect(t.host.runDelete).not.toHaveBeenCalled()
    expect(t.setCreaseCalls[0]).toEqual([7n, [5n, 6n], true])
    click(t.tool, edgeSnap(7n, 5n))
    expect(t.host.runDelete).toHaveBeenCalledWith([object(7n)], [], [])
  })

  it('Ctrl-click on a box edge under a twin line creases the box edge; a plain click still erases the line', (ctx) => {
    requiresPreview(ctx, 'smooth')
    // The snap names the twin (a detached sketch edge) first and carries the
    // Object edge it yielded to as secondary provenance.
    const twin: Snap = {
      x: 0, y: 0, z: 0, kind: 'on-edge', sketch: 3n, element: 9n, elementKind: 'sketch-edge',
      yieldedObject: 7n, yieldedElement: 5n,
    }
    const t = makeCreaseTool({ '7:5': { smooth: 0, group: [5n, 6n] } })
    t.setRef(drawn('twin'))
    t.setPick(at(drawn('twin')))
    t.tool.setCreaseModifier(true)
    hover(t, 100, 100, twin)
    expect(t.tool.statusHint()).not.toContain('works on the edges of solids')
    click(t.tool, twin, { ctrl: true })
    expect(t.setCreaseCalls[0]).toEqual([7n, [5n, 6n], true])
    click(t.tool, twin)
    expect(t.host.runDelete).toHaveBeenCalledWith([drawn('twin')], [], [])
    expect(t.setCreaseCalls).toHaveLength(1)
  })

  it('Ctrl-click on one facet of a faceted round creases the whole base ring', (ctx) => {
    requiresPreview(ctx, 'smooth')
    const t = makeCreaseTool({ '7:5': { smooth: 0, group: [5n], ring: [5n, 6n, 7n, 8n] } })
    click(t.tool, edgeSnap(7n, 5n), { ctrl: true })
    expect(t.setCreaseCalls[0]).toEqual([7n, [5n, 6n, 7n, 8n], true])
  })

  it('Ctrl-click creases the whole logical edge, and again lets it soften', (ctx) => {
    requiresPreview(ctx, 'smooth')
    const t = makeCreaseTool({ '7:5': { smooth: 0, group: [5n, 6n] } })
    click(t.tool, edgeSnap(7n, 5n), { ctrl: true })
    expect(t.setCreaseCalls[0]).toEqual([7n, [5n, 6n], true])
    expect(t.host.onCreaseCommit).toHaveBeenCalledWith({ objectIds: [7n], componentIds: [], instanceIds: [] })
    expect(t.onToast).toHaveBeenLastCalledWith('Creased the edge. It stays sharp under Smooth.')
    click(t.tool, edgeSnap(7n, 5n), { ctrl: true })
    expect(t.setCreaseCalls[1]).toEqual([7n, [5n, 6n], false])
    expect(t.onToast).toHaveBeenLastCalledWith('Uncreased the edge. It softens under Smooth again.')
  })

  it('shows the crease status while the modifier is held', (ctx) => {
    requiresPreview(ctx, 'smooth')
    const t = makeCreaseTool({ '7:5': { smooth: 0, group: [5n] }, '7:9': { smooth: 0, group: [9n], creased: true } })
    t.tool.setCreaseModifier(true)
    t.tool.onPointerMove(edgeSnap(7n, 5n), RAY)
    expect(t.tool.statusHint()).toBe('Crease: keeps this edge sharp under Smooth')
    t.tool.onPointerMove(edgeSnap(7n, 9n), RAY)
    expect(t.tool.statusHint()).toBe('Uncrease: lets this edge soften under Smooth')
  })

  it('a tangent edge is creased on its own', (ctx) => {
    requiresPreview(ctx, 'smooth')
    const t = makeCreaseTool({ '7:5': { smooth: 1, group: [] } })
    click(t.tool, edgeSnap(7n, 5n), { ctrl: true })
    expect(t.setCreaseCalls[0]).toEqual([7n, [5n], true])
  })

  it('a soft seam says so under the modifier, and Ctrl-click shows the kernel refusal', (ctx) => {
    requiresPreview(ctx, 'smooth')
    const t = makeCreaseTool({ '7:5': { smooth: 2, group: [] } }, { setCreaseThrows: 'CreaseOnSoftEdge: seam' })
    t.tool.setCreaseModifier(true)
    t.tool.onPointerMove(edgeSnap(7n, 5n), RAY)
    expect(t.tool.statusHint()).toBe("Soft seams can't be creased.")
    click(t.tool, edgeSnap(7n, 5n), { ctrl: true })
    expect(t.onToast).toHaveBeenCalledWith("Soft seams can't be creased.", 'CreaseOnSoftEdge')
    expect(t.host.onCreaseCommit).not.toHaveBeenCalled()
  })

  it('a hard edge that bends nowhere is a drawn line: Ctrl-click neither creases nor erases it', (ctx) => {
    requiresPreview(ctx, 'smooth')
    const t = makeCreaseTool({ '7:5': { smooth: 0, group: [] } })
    t.setRef(drawn('imprint'))
    t.tool.setCreaseModifier(true)
    t.tool.onPointerMove(edgeSnap(7n, 5n), RAY)
    expect(t.tool.statusHint()).toMatch(/to erase this line\.$/)
    click(t.tool, edgeSnap(7n, 5n), { ctrl: true })
    expect(t.scene.set_crease).not.toHaveBeenCalled()
    expect(t.host.runDelete).not.toHaveBeenCalled()
  })

  it('Ctrl-click on a component copy edge creases nothing and says to open it', (ctx) => {
    requiresPreview(ctx, 'smooth')
    const t = makeCreaseTool({ '7:5': { smooth: 0, group: [5n] } })
    click(t.tool, edgeSnap(7n, 5n, 9n), { ctrl: true })
    expect(t.scene.set_crease).not.toHaveBeenCalled()
    expect(t.tool.statusHint()).toBe('Open the component first to crease its edges.')
  })

  it('a Ctrl drag skips drawn lines and toggles each solid edge from its own flag', (ctx) => {
    requiresPreview(ctx, 'smooth')
    const t = makeCreaseTool({ '7:5': { smooth: 0, group: [5n] }, '7:8': { smooth: 0, group: [8n], creased: true } })
    const line = drawn('a')
    t.tool.setCreaseModifier(true)
    t.tool.onPointerMove(edgeSnap(7n, 5n), RAY)
    t.tool.onPointerDown(edgeSnap(7n, 5n), RAY)
    t.tool.onPointerRawDown(0, 0)
    t.tool.onPointerScreenMove(40, 0)
    t.tool.onPointerMove(edgeSnap(7n, 8n), RAY)
    t.setRef(line)
    t.tool.onPointerMove(null, RAY)
    t.tool.onPointerUp(null, RAY)
    expect(t.host.runDelete).not.toHaveBeenCalled()
    expect(t.host.clearSelection).not.toHaveBeenCalled()
    expect(t.setCreaseCalls).toEqual([[7n, [5n], true], [7n, [8n], false]])
    expect(t.scene.history_bracket_commit).toHaveBeenLastCalledWith('Crease')
  })

  it('Escape during a Ctrl drag drops the edges so far; the drag carries on', (ctx) => {
    requiresPreview(ctx, 'smooth')
    const t = makeCreaseTool({ '7:5': { smooth: 0, group: [5n] }, '7:8': { smooth: 0, group: [8n] } })
    t.tool.setCreaseModifier(true)
    t.tool.onPointerMove(edgeSnap(7n, 5n), RAY)
    t.tool.onPointerDown(edgeSnap(7n, 5n), RAY)
    t.tool.onPointerRawDown(0, 0)
    t.tool.onPointerScreenMove(40, 0)
    t.tool.onKey({ key: 'Escape' } as KeyboardEvent)
    t.tool.onPointerMove(edgeSnap(7n, 8n), RAY)
    t.tool.onPointerUp(null, RAY)
    expect(t.setCreaseCalls).toEqual([[7n, [8n], true]])
  })

  it('aborts the bracket when a crease in a drag is refused', (ctx) => {
    requiresPreview(ctx, 'smooth')
    const t = makeCreaseTool(
      { '7:5': { smooth: 0, group: [5n] }, '7:8': { smooth: 0, group: [8n] } },
      { setCreaseThrows: 'CreaseOnBoundary: opening' },
    )
    t.tool.setCreaseModifier(true)
    t.tool.onPointerMove(edgeSnap(7n, 5n), RAY)
    t.tool.onPointerDown(edgeSnap(7n, 5n), RAY)
    t.tool.onPointerRawDown(0, 0)
    t.tool.onPointerScreenMove(40, 0)
    t.tool.onPointerMove(edgeSnap(7n, 8n), RAY)
    t.tool.onPointerUp(null, RAY)
    expect(t.scene.history_bracket_abort).toHaveBeenCalledOnce()
    expect(t.onToast).toHaveBeenCalledWith("An edge on an opening can't be creased.", 'CreaseOnBoundary')
  })

  it('a soft seam inside a Ctrl drag creases the rest and toasts once', (ctx) => {
    requiresPreview(ctx, 'smooth')
    const t = makeCreaseTool({
      '7:5': { smooth: 0, group: [5n] },
      '7:6': { smooth: 2, group: [] },
      '7:8': { smooth: 0, group: [8n] },
    })
    t.tool.setCreaseModifier(true)
    t.tool.onPointerMove(edgeSnap(7n, 5n), RAY)
    t.tool.onPointerDown(edgeSnap(7n, 5n), RAY)
    t.tool.onPointerRawDown(0, 0)
    t.tool.onPointerScreenMove(40, 0)
    t.tool.onPointerMove(edgeSnap(7n, 6n), RAY) // the seam
    t.tool.onPointerMove(edgeSnap(7n, 8n), RAY)
    t.tool.onPointerUp(null, RAY)
    expect(t.setCreaseCalls).toEqual([[7n, [5n], true], [7n, [8n], true]])
    expect(t.scene.history_bracket_abort).not.toHaveBeenCalled()
    expect(t.scene.history_bracket_commit).toHaveBeenLastCalledWith('Crease')
    // One seam warning, then the one confirmation for the rest.
    expect(t.onToast).toHaveBeenCalledTimes(2)
    expect(t.onToast).toHaveBeenNthCalledWith(1, "Soft seams can't be creased.", 'CreaseOnSoftEdge')
    expect(t.onToast).toHaveBeenLastCalledWith('Creased 2 edges. They stay sharp under Smooth.')
  })

  it('a Ctrl drag over a creased and an uncreased edge says both', (ctx) => {
    requiresPreview(ctx, 'smooth')
    const t = makeCreaseTool({
      '7:5': { smooth: 0, group: [5n], creased: true },
      '7:8': { smooth: 0, group: [8n] },
    })
    t.tool.setCreaseModifier(true)
    t.tool.onPointerMove(edgeSnap(7n, 5n), RAY)
    t.tool.onPointerDown(edgeSnap(7n, 5n), RAY)
    t.tool.onPointerRawDown(0, 0)
    t.tool.onPointerScreenMove(40, 0)
    t.tool.onPointerMove(edgeSnap(7n, 8n), RAY)
    t.tool.onPointerUp(null, RAY)
    expect(t.setCreaseCalls).toEqual([[7n, [5n], false], [7n, [8n], true]])
    expect(t.onToast).toHaveBeenLastCalledWith('Creased one edge and uncreased one.')
  })

  it('a component member is refused in a Ctrl drag too: nothing is creased', (ctx) => {
    requiresPreview(ctx, 'smooth')
    const t = makeCreaseTool({ '7:5': { smooth: 0, group: [5n] } })
    t.tool.setCreaseModifier(true)
    t.tool.onPointerMove(edgeSnap(7n, 5n, 9n), RAY)
    t.tool.onPointerDown(edgeSnap(7n, 5n, 9n), RAY)
    t.tool.onPointerRawDown(0, 0)
    t.tool.onPointerScreenMove(40, 0)
    t.tool.onPointerMove(edgeSnap(7n, 5n, 9n), RAY)
    t.tool.onPointerUp(null, RAY)
    expect(t.scene.set_crease).not.toHaveBeenCalled()
    expect(t.host.onCreaseCommit).not.toHaveBeenCalled()
  })
})

// ── Lock (OW-1): a locked Object, and the drawing on it, are left behind ──
describe('EraserTool — locked things are left behind', () => {
  const CTX = '{"plane":[0,0,0,0,0,1]}'
  const ownedBy = (object: number) => planeUnitsMock({
    [CTX]: { units: [{ key: 1, edges: [{ key: 5, a: [0, 0, 0], b: [1, 0, 0], store: { kind: 'topology', object } }] }] },
  })
  const lineRef = (): NodeRef => ({ kind: 'draft-edge', id: 1n, ctx: CTX, key: hexKey(5) })
  const freeze = (scene: unknown, object: bigint) => {
    const s = scene as Record<string, unknown>
    s.node_frozen = vi.fn((kind: number, id: bigint) => (kind === 0 && id === object ? { kind: 'object', id } : undefined))
    s.node_locked = vi.fn((kind: number, id: bigint) => kind === 0 && id === object)
    s.definition_usage = vi.fn(() => 1)
  }

  it('a line on a locked Object: hover says Locked; the click erases nothing and toasts with the Unlock target', () => {
    const t = makeTool()
    Object.assign(t.scene, ownedBy(7))
    freeze(t.scene, 7n)
    t.setPick(at(lineRef()))
    hover(t)
    expect(t.tool.hoverHint()).toBe('Locked')
    click(t.tool, null)
    expect(t.host.runDelete).not.toHaveBeenCalled()
    expect(t.onToast).toHaveBeenCalledWith('Locked', 'LockedHint:object:7')
  })

  it('the same line on a free Object is erased', () => {
    const t = makeTool()
    Object.assign(t.scene, ownedBy(8))
    freeze(t.scene, 7n)
    const ref = lineRef()
    t.setPick(at(ref))
    click(t.tool, null)
    expect(t.host.runDelete).toHaveBeenCalledWith([ref], [], [])
    expect(t.onToast).not.toHaveBeenCalled()
  })

  it('a drag leaves a locked Object behind with one toast, and erases the rest', () => {
    const t = makeTool()
    freeze(t.scene, 7n)
    t.setPickFn((x) => (x < 4 ? at(object(7n)) : x >= 20 && x < 24 ? at(guide(4n)) : null))
    dragThrough(t, 0, [40])
    t.tool.onPointerUp(null, RAY)
    expect(t.host.runDelete).toHaveBeenCalledWith([], [4n], [])
    expect(t.onToast).toHaveBeenCalledOnce()
  })
})
