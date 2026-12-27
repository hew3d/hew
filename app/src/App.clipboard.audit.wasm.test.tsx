/**
 * Audit tests (area G, clipboard): Copy, Cut and Paste through the real App
 * and the real compiled kernel. Only the viewport is stood in. The skipped
 * ones wait for a decision.
 */

import { readFile } from 'node:fs/promises'
import { resolve } from 'node:path'
import { render, screen, fireEvent, waitFor, within, act, cleanup } from '@testing-library/react'
import * as THREE from 'three'
import { afterEach, beforeAll, beforeEach, describe, expect, it, vi } from 'vitest'
import init, { Scene } from './wasm/pkg/wasm_api.js'

const holder = vi.hoisted(() => ({ scene: null as unknown }))
vi.mock('./wasm/loader', () => ({
  loadKernel: vi.fn(async () => ({
    version: () => '0.1.0-test',
    demo_mesh: vi.fn(),
    newScene: () => holder.scene,
  })),
}))
vi.mock('./viewport/Viewport', () => ({ default: vi.fn(() => null) }))
vi.mock('./io/recents', () => ({
  listRecents: vi.fn(async () => []),
  recordRecent: vi.fn(async () => undefined),
}))

import App from './App'
import Viewport from './viewport/Viewport'
import { clearClipboard } from './clipboard/modelClipboard'
import { setCopiesLinked } from './settings/editing'
import { setShowWelcome } from './settings/welcomeScreen'
import { LibraryPlaceTool, type LibraryPlacement } from './tools/LibraryPlaceTool'
import type { Scene as WasmScene } from './wasm/loader'

beforeAll(async () => {
  await init({ module_or_path: await readFile(resolve(process.cwd(), 'src/wasm/pkg/wasm_api_bg.wasm')) })
})

let scene: Scene
let placement: LibraryPlacement | null
beforeEach(() => {
  scene = new Scene()
  holder.scene = scene
  placement = null
  clearClipboard()
  setShowWelcome(false)
  setCopiesLinked(true)
  Element.prototype.scrollIntoView = vi.fn()
})
afterEach(() => {
  cleanup()
  vi.unstubAllGlobals()
})

type Ref = { kind: 'object' | 'group' | 'instance'; id: bigint }
const KIND = { object: 0, group: 1, instance: 2 } as const

function makeBox(x0: number, y0: number, w = 1, d = 1, h = 1): bigint {
  const s = scene.begin_sketch_on_plane(0, 0, 0, 0, 0, 1)
  const c = [[x0, y0], [x0 + w, y0], [x0 + w, y0 + d], [x0, y0 + d]]
  for (let i = 0; i < 4; i++) {
    const [a, b] = [c[i], c[(i + 1) % 4]]
    scene.sketch_add_segment(s, a[0], a[1], 0, b[0], b[1], 0)
  }
  return scene.extrude_region(s, Array.from(scene.sketch_regions(s))[0], h)
}

/** World bounding box [min, max] of a placed node. */
function bounds(node: Ref): number[] {
  const out = [Infinity, Infinity, Infinity, -Infinity, -Infinity, -Infinity]
  const add = (b: ArrayLike<number>) => {
    for (let i = 0; i < 3; i++) {
      out[i] = Math.min(out[i], b[i])
      out[i + 3] = Math.max(out[i + 3], b[i + 3])
    }
  }
  if (node.kind === 'object') add(scene.object_bounds(node.id))
  else if (node.kind === 'instance') {
    const pose = scene.instance_pose(node.id)!
    for (const o of scene.instance_expanded_members(node.id)) add(scene.object_bounds(o, pose))
  } else throw new Error('not needed')
  return out
}

const tops = (): Ref[] =>
  scene.top_level_nodes().map((n) => ({ kind: n.kind as Ref['kind'], id: n.id }))
const newSince = (before: Ref[]): Ref[] =>
  tops().filter((n) => !before.some((b) => b.kind === n.kind && b.id === n.id))
const toasts = (): string[] => screen.queryAllByTestId('toast').map((t) => t.textContent ?? '')
const settle = () => act(async () => { await new Promise((r) => setTimeout(r, 60)) })

async function start() {
  render(<App />)
  await waitFor(() => screen.getByTitle('Rectangle (R)'), { timeout: 5000 })
  const calls = vi.mocked(Viewport).mock.calls
  const props = () => calls[calls.length - 1][0] as unknown as {
    apiRef: { current: unknown }
    onSelectMany: (items: Ref[], mode: 'replace') => void
    onSessionChange: (frames: { node: Ref; label: string }[]) => void
  }
  const api: Record<string, unknown> = {
    refreshScene: () => {},
    hasArmedGesture: () => false,
    sessionStack: () => [],
    sessionMembers: () => null,
    getSelectedIds: () => [],
    getEffectiveHiddenIds: () => ({ objects: [], instances: [] }),
    getHiddenIds: () => ({ objects: [], instances: [] }),
    armLibraryPlacement: (p: LibraryPlacement) => { placement = p },
    runDelete: (nodes: Ref[]) => {
      scene.delete_selection(
        Uint8Array.from(nodes.map((n) => KIND[n.kind])),
        BigUint64Array.from(nodes.map((n) => n.id)),
      )
    },
  }
  act(() => {
    props().apiRef.current = new Proxy(api, {
      get: (t, k) => (k in t ? t[k as string] : k === 'then' ? undefined : () => undefined),
    })
  })
  const select = (...n: Ref[]) => act(() => { props().onSelectMany(n, 'replace') })
  const chord = async (key: string, shiftKey = false) => {
    act(() => { fireEvent.keyDown(window, { key, code: `Key${key.toUpperCase()}`, ctrlKey: true, shiftKey }) })
    await settle()
  }
  const editMenu = async (label: string) => {
    const bar = () => within(screen.getByTestId('menu-bar'))
    await settle()
    act(() => { fireEvent.click(bar().getByText('Edit')) })
    act(() => { fireEvent.mouseDown(bar().getByText(label)) })
    await settle()
  }
  return {
    select,
    editMenu,
    copy: () => chord('c'),
    cut: () => chord('x'),
    paste: () => chord('v'),
    pasteInPlace: () => chord('V', true),
    openGroup: (id: bigint) => act(() => {
      scene.open_group_session(id)
      props().onSessionChange([{ node: { kind: 'group', id }, label: 'G' }])
    }),
  }
}

/** Click the armed cursor paste at (x, y) on the ground. */
function clickPlacement(x: number, y: number) {
  const said: string[] = []
  let ids: Ref[] = []
  const tool = new LibraryPlaceTool(
    scene as unknown as WasmScene,
    new THREE.Group(),
    placement!,
    (r) => { ids = r.rootIds.map((id, i) => ({ kind: (['object', 'group', 'instance'] as const)[r.rootKinds[i]], id })) },
    () => {},
    (m) => said.push(m),
  )
  act(() => {
    tool.onPointerDown(
      { x, y, z: 0 } as never,
      { origin: [x, y, 10], direction: [0, 0, -1] } as never,
    )
  })
  return { ids, said }
}

/** Drawing axes moved to (ox, oy, 0) and turned `deg` about Z. */
function moveAxes(ox: number, oy: number, deg: number) {
  const a = (deg * Math.PI) / 180
  scene.set_axes(ox, oy, 0, Math.cos(a), Math.sin(a), 0, -Math.sin(a), Math.cos(a), 0)
}

function close(actual: number[], expected: number[]) {
  expected.forEach((v, i) => expect(actual[i]).toBeCloseTo(v, 5))
}

describe('Paste into an open group (G1)', () => {
  it('G1: Paste In Place of a loose box inside another group places a copy', async () => {
    const loose = makeBox(0, 0)
    const inner = makeBox(5, 0)
    const other = makeBox(8, 0)
    const group = scene.group_nodes(Uint8Array.of(0, 0), BigUint64Array.of(inner, other))
    const app = await start()
    app.select({ kind: 'object', id: loose })
    await app.copy()
    app.openGroup(group)
    const count = () => scene.object_ids().length + scene.instance_ids().length
    const before = count()
    await app.pasteInPlace()
    expect(toasts().filter((t) => /open for editing/i.test(t))).toEqual([])
    expect(count()).toBeGreaterThan(before)
  })
})

describe('Cut when the clipboard cannot be written (G4)', () => {
  it('G4: a box that was Cut can still be pasted back', async () => {
    const box = makeBox(0, 0)
    const app = await start()
    app.select({ kind: 'object', id: box })
    // A page served over plain http has no crypto.subtle.
    const real = globalThis.crypto
    vi.stubGlobal('crypto', {
      randomUUID: () => real.randomUUID(),
      getRandomValues: (a: Uint8Array<ArrayBuffer>) => real.getRandomValues(a),
    })
    await app.cut()
    await app.pasteInPlace()
    expect(tops()).toHaveLength(1)
  })
})

describe('Paste keeps what the original carries (G5)', () => {
  it('G5: a linked Paste In Place of a named, tagged component keeps name and tag', async () => {
    const box = makeBox(0, 0)
    scene.make_component(Uint8Array.of(0), BigUint64Array.of(box))
    const inst = scene.instance_ids()[0]
    scene.set_node_name(2, inst, 'Door A')
    scene.add_node_tag(2, inst, ['Roof'])
    const app = await start()
    app.select({ kind: 'instance', id: inst })
    await app.copy()
    const before = tops()
    await app.pasteInPlace()
    const [pasted] = newSince(before)
    expect(pasted).toBeDefined()
    expect(scene.node_tags(2, pasted.id)).toEqual(['Roof'])
    expect(scene.instance_name(pasted.id)).toBe('Door A')
  })
})

describe('Paste linked that cannot link (G7)', () => {
  // G7 held: greying the item is open fork A4-22.
  it.fails('G7: Edit > Paste linked is not offered and then refused after the original is deleted', async () => {
    setCopiesLinked(false)
    const box = makeBox(0, 0)
    const app = await start()
    app.select({ kind: 'object', id: box })
    await app.copy()
    scene.delete_selection(Uint8Array.of(0), BigUint64Array.of(box))
    await app.editMenu('Paste linked')
    expect(toasts().filter((t) => /can.t be pasted linked/i.test(t))).toEqual([])
  })
})

describe('Paste of things under a lock (G8, G10)', () => {
  it('G8: a copied member of a locked group can be pasted', async () => {
    const a = makeBox(0, 0)
    const b = makeBox(3, 0)
    const group = scene.group_nodes(Uint8Array.of(0, 0), BigUint64Array.of(a, b))
    scene.set_nodes_locked(Uint8Array.of(1), BigUint64Array.of(group), true)
    const app = await start()
    app.select({ kind: 'object', id: a })
    await app.copy()
    const before = tops()
    await app.pasteInPlace()
    expect(toasts().filter((t) => /lock/i.test(t))).toEqual([])
    expect(newSince(before).length).toBe(1)
  })

  // G10 held: painting a new copy of a locked definition is undecided.
  it.fails('G10: a copied locked, painted object can be pasted', async () => {
    const box = makeBox(0, 0)
    scene.set_object_material(box, scene.add_material('Red', 200, 0, 0, 255))
    scene.set_nodes_locked(Uint8Array.of(0), BigUint64Array.of(box), true)
    const app = await start()
    app.select({ kind: 'object', id: box })
    await app.copy()
    const count = () => tops().length
    const before = count()
    await app.pasteInPlace()
    expect(toasts().filter((t) => /lock/i.test(t))).toEqual([])
    expect(count()).toBe(before + 1)
  })
})

describe('Paste independent (G9)', () => {
  it('G9: two independent pastes of one component do not share a definition', async () => {
    const box = makeBox(0, 0)
    scene.make_component(Uint8Array.of(0), BigUint64Array.of(box))
    const inst = scene.instance_ids()[0]
    const app = await start()
    app.select({ kind: 'instance', id: inst })
    await app.copy()
    const before = tops()
    await app.editMenu('Paste independent')
    clickPlacement(5, 0)
    await app.editMenu('Paste independent')
    clickPlacement(10, 0)
    const pasted = newSince(before)
    expect(pasted).toHaveLength(2)
    expect(scene.instance_def(pasted[0].id)).not.toBe(scene.instance_def(inst))
    expect(scene.instance_def(pasted[1].id)).not.toBe(scene.instance_def(pasted[0].id))
  })
})

describe('Paste with moved drawing axes (G11, G12)', () => {
  it('G11: a box pasted at the cursor keeps its orientation', async () => {
    const box = makeBox(2, 0, 2, 1, 1)
    moveAxes(0, 0, 30)
    const app = await start()
    app.select({ kind: 'object', id: box })
    await app.copy()
    await app.paste()
    expect(placement).not.toBeNull()
    const { ids } = clickPlacement(6, 6)
    expect(ids).toHaveLength(1)
    const b = bounds(ids[0])
    close([b[3] - b[0], b[4] - b[1], b[5] - b[2]], [2, 1, 1])
  })

  it('G12: linked Paste In Place lands where the box was copied from', async () => {
    const box = makeBox(2, 0)
    moveAxes(1, 1, 0)
    const app = await start()
    app.select({ kind: 'object', id: box })
    await app.copy()
    const copiedAt = bounds({ kind: 'object', id: box })
    scene.transform_selection(
      Uint8Array.of(0),
      BigUint64Array.of(box),
      new BigUint64Array(0),
      Float64Array.of(1, 0, 0, 5, 0, 1, 0, 0, 0, 0, 1, 0),
    )
    const before = tops()
    await app.pasteInPlace()
    // The wrap replaces the original with a placement, so two nodes are new.
    const xs = newSince(before).map((n) => bounds(n)[0]).sort((a, b) => a - b)
    expect(xs.length).toBeGreaterThan(0)
    expect(xs[0]).toBeCloseTo(copiedAt[0], 5)
  })
})

describe('An armed Paste linked whose original is deleted (G13)', () => {
  // G13 held: it needs a new message.
  it.fails('G13: the person is told the copy was not linked', async () => {
    const box = makeBox(0, 0)
    const app = await start()
    app.select({ kind: 'object', id: box })
    await app.copy()
    setCopiesLinked(false)
    await app.editMenu('Paste linked')
    expect(placement).not.toBeNull()
    scene.delete_selection(Uint8Array.of(0), BigUint64Array.of(box))
    const { ids, said } = clickPlacement(5, 0)
    await settle()
    expect(ids).toHaveLength(1)
    expect([...said, ...toasts()].filter((t) => /link/i.test(t))).not.toEqual([])
  })
})

describe('The paste ghost (G21)', () => {
  it('G21: shows the current shape of a box edited after Copy', async () => {
    const box = makeBox(0, 0)
    const app = await start()
    app.select({ kind: 'object', id: box })
    await app.copy()
    scene.transform_selection(
      Uint8Array.of(0),
      BigUint64Array.of(box),
      new BigUint64Array(0),
      Float64Array.of(1, 0, 0, 0, 0, 1, 0, 0, 0, 0, 3, 0),
    )
    await app.paste()
    expect(placement).not.toBeNull()
    expect(placement!.bboxMax[2] - placement!.bboxMin[2]).toBeCloseTo(3, 5)
  })
})

describe('An armed linked paste that falls back to a plain one (Q2)', () => {
  it('places what the preview showed when the original is deleted', async () => {
    const box = makeBox(2, 0, 2, 1, 1)
    const app = await start()
    app.select({ kind: 'object', id: box })
    await app.copy()
    moveAxes(0, 0, 90)
    await app.paste()
    expect(placement).not.toBeNull()
    scene.delete_selection(Uint8Array.of(0), BigUint64Array.of(box))
    const { ids } = clickPlacement(6, 6)
    expect(ids).toHaveLength(1)
    const b = bounds(ids[0])
    close([b[3] - b[0], b[4] - b[1], b[5] - b[2]], [2, 1, 1])
  })
})

/** Whether an Edit menu item is drawn greyed. */
async function greyed(label: string): Promise<boolean> {
  await settle()
  act(() => { fireEvent.click(within(screen.getByTestId('menu-bar')).getByText('Edit')) })
  const row = within(screen.getByTestId('menu-bar')).getByText(label).closest('div') as HTMLElement
  const off = row.style.cursor === 'default'
  act(() => { fireEvent.click(within(screen.getByTestId('menu-bar')).getByText('Edit')) })
  return off
}

describe('Paste linked is greyed when nothing can be linked', () => {
  it('greys it once the original is deleted', async () => {
    setCopiesLinked(false)
    const box = makeBox(0, 0)
    const app = await start()
    app.select({ kind: 'object', id: box })
    await app.copy()
    expect(await greyed('Paste linked')).toBe(false)
    act(() => { scene.delete_selection(Uint8Array.of(0), BigUint64Array.of(box)) })
    app.select()
    expect(await greyed('Paste linked')).toBe(true)
  })

  it('greys it while another group is open, and a paste says it is independent', async () => {
    setCopiesLinked(false)
    const loose = makeBox(0, 0)
    const group = scene.group_nodes(Uint8Array.of(0), BigUint64Array.of(makeBox(5, 0)))
    const app = await start()
    app.select({ kind: 'object', id: loose })
    await app.copy()
    app.openGroup(group)
    expect(await greyed('Paste linked')).toBe(true)
    setCopiesLinked(true)
    await app.pasteInPlace()
    expect(toasts().join(' ')).toContain('Pasted as an independent copy')
    expect(scene.instance_ids()).toHaveLength(0)
  })

  it('says so after a cursor paste that could not link', async () => {
    const a = makeBox(0, 0)
    const group = scene.group_nodes(Uint8Array.of(0, 0), BigUint64Array.of(a, makeBox(3, 0)))
    scene.set_nodes_locked(Uint8Array.of(1), BigUint64Array.of(group), true)
    const app = await start()
    app.select({ kind: 'object', id: a })
    await app.copy()
    await app.paste()
    const { ids, said } = clickPlacement(8, 8)
    expect(ids).toHaveLength(1)
    expect(said).toEqual(["Pasted as an independent copy: the original can't be linked right now."])
  })

  it('says the original is gone when it was deleted while the preview was up', async () => {
    const box = makeBox(0, 0)
    const app = await start()
    app.select({ kind: 'object', id: box })
    await app.copy()
    await app.paste()
    scene.delete_selection(Uint8Array.of(0), BigUint64Array.of(box))
    const { ids, said } = clickPlacement(5, 0)
    expect(ids).toHaveLength(1)
    expect(said).toEqual(['Pasted as an independent copy: the original is gone.'])
  })
})

describe('A linked paste places what was copied', () => {
  const quarter = Float64Array.of(0, -1, 0, 0, 1, 0, 0, 0, 0, 0, 1, 0)

  it('keeps the turn a component had at Copy, in the preview and the copy', async () => {
    scene.make_component(Uint8Array.of(0), BigUint64Array.of(makeBox(2, 0, 2, 1)))
    const inst = scene.instance_ids()[0]
    const app = await start()
    app.select({ kind: 'instance', id: inst })
    await app.copy()
    scene.transform_selection(Uint8Array.of(2), BigUint64Array.of(inst), new BigUint64Array(0), quarter)
    await app.paste()
    expect(placement!.bboxMax[0] - placement!.bboxMin[0]).toBeCloseTo(2, 5)
    const { ids } = clickPlacement(10, 10)
    const b = bounds(ids[0])
    close([b[3] - b[0], b[4] - b[1]], [2, 1])
    close([(b[0] + b[3]) / 2, (b[1] + b[4]) / 2], [10, 10])
  })

  it('puts two moved loose boxes back in their copied places', async () => {
    const a = makeBox(2, 0)
    const b = makeBox(5, 0)
    const app = await start()
    app.select({ kind: 'object', id: a }, { kind: 'object', id: b })
    await app.copy()
    scene.transform_selection(Uint8Array.of(0), BigUint64Array.of(b), new BigUint64Array(0), Float64Array.of(1, 0, 0, 7, 0, 1, 0, 3, 0, 0, 1, 0))
    const before = tops()
    await app.pasteInPlace()
    // The two wraps stand where the originals are; the copies come after.
    const xs = newSince(before).map((n) => Math.round(bounds(n)[0])).sort((x, y) => x - y)
    expect(xs).toEqual([2, 2, 5, 12])
  })
})
