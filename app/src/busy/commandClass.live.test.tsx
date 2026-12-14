/**
 * D4: a `live` class is proven, not asserted. App is mounted over the REAL
 * compiled kernel and the real Viewport (only the WebGL renderer is a stub),
 * a harness compound holds the document, and every `live` command is sent
 * through the App funnel. Any scene call the kernel answers with
 * `DocumentBusy` fails the test, whether the app lets it escape or swallows
 * it: the scene is wrapped so each refusal is recorded as it is made.
 *
 * The wrapper also answers `busy()` with false. The funnel and the viewport
 * ask that to drop input early, which would let a writing command pass this
 * test without ever running; the kernel's own guard is what is being probed.
 */
import { readFile } from 'node:fs/promises'
import { dirname, resolve } from 'node:path'
import { fileURLToPath } from 'node:url'
import { act, render, waitFor } from '@testing-library/react'
import { afterAll, afterEach, beforeAll, beforeEach, describe, expect, it, vi } from 'vitest'
import init, { Scene, version } from '../wasm/pkg/wasm_api.js'
import { getBusy } from '../api/busyState'
import { setShowWelcome } from '../settings/welcomeScreen'
import { allCommandIds } from '../test/commandIds'
import { busyClass } from './commandClass'

const probe = vi.hoisted(() => ({
  /** `method` of every scene call refused with DocumentBusy since the last reset. */
  refused: [] as string[],
  scene: null as null | object,
  runExtra: null as null | ((id: string) => void),
}))

/** `scene`, recording every DocumentBusy it raises and claiming to be free. */
function probed<T extends object>(scene: T): T {
  const note = (method: string, said: unknown): void => {
    const text = said instanceof Error ? `${said.name} ${said.message} ${(said as { code?: string }).code}` : String(said)
    if (text.includes('DocumentBusy')) probe.refused.push(method)
  }
  return new Proxy(scene, {
    get(target, key) {
      const value: unknown = Reflect.get(target, key, target)
      if (key === 'busy') return () => false
      if (typeof value !== 'function' || key === 'constructor' || typeof key !== 'string') return value
      return (...args: unknown[]) => {
        try {
          const out: unknown = value.apply(target, args)
          // A bus reply carries a refusal as text.
          if (typeof out === 'string' && out.includes('"DocumentBusy"')) probe.refused.push(key)
          return out
        } catch (err) {
          note(key, err)
          throw err
        }
      }
    },
  })
}

vi.mock('../wasm/loader', () => ({
  loadKernel: async () => ({
    version,
    demo_mesh: vi.fn(),
    newScene: () => {
      const scene = probed(new Scene())
      probe.scene = scene
      return scene
    },
  }),
}))

// jsdom has no WebGL: every renderer method does nothing.
vi.mock('three', async (importOriginal) => {
  const actual = await importOriginal<typeof import('three')>()
  class StubRenderer {
    constructor() {
      const own: Record<string | symbol, unknown> = {
        domElement: document.createElement('canvas'),
        shadowMap: {},
        info: { render: {}, memory: {} },
        capabilities: { getMaxAnisotropy: () => 1, maxTextureSize: 4096 },
        getSize: (v: { set(x: number, y: number): unknown }) => v.set(800, 600),
        getDrawingBufferSize: (v: { set(x: number, y: number): unknown }) => v.set(800, 600),
        getPixelRatio: () => 1,
        getContext: () => null,
        getClearColor: (c: unknown) => c,
        getClearAlpha: () => 1,
        getRenderTarget: () => null,
      }
      return new Proxy(own, {
        get: (t, key) => {
          if (!(key in t) && key !== 'then') t[key] = () => {}
          return t[key]
        },
      })
    }
  }
  return { ...actual, WebGLRenderer: StubRenderer }
})

// The funnel's door: the rail's `onRunExtra` is `menuActionRef.current(id)`.
vi.mock('../panels/ToolRail', async (importOriginal) => {
  const actual = await importOriginal<typeof import('../panels/ToolRail')>()
  const { createElement } = await import('react')
  return {
    ...actual,
    ToolRail: (props: Parameters<typeof actual.ToolRail>[0]) => {
      probe.runExtra = props.onRunExtra ?? null
      return createElement(actual.ToolRail, props)
    },
  }
})

import App from '../App'

const settle = () => act(() => new Promise<void>((r) => setTimeout(r, 40)))

/** Mounts a fresh App holding a box and a section plane, then opens a harness
 *  compound. One App per command: a command that opens a modal, or that
 *  throws and takes the tree down, must not decide what the next one proves. */
async function heldApp() {
  const view = render(<App />)
  await waitFor(() => expect(window.__hew_test?.isReady()).toBe(true), { timeout: 15_000 })
  await waitFor(() => expect(probe.runExtra).not.toBeNull())
  const harness = window.__hew_test!
  // Something to look at, frame, select and cut.
  act(() => {
    harness.selectObjects([harness.drawBox([0, 0, 0], [1, 1, 0], 1)])
    harness.setSectionPlane({ origin: [0, 0, 0.5], normal: [0, 0, 1], active: true })
  })
  await settle()
  act(() => {
    harness.beginCompound('Hold')
  })
  expect(getBusy()).not.toBeNull()
  await settle()
  // Nothing the app does on its own may be blamed on the command.
  expect(probe.refused).toEqual([])
  return view
}

const live = [...allCommandIds(), 'plugin-toolbar:org.hew3d.harness:main'].filter((id) => busyClass(id) === 'live')

beforeAll(async () => {
  const here = dirname(fileURLToPath(import.meta.url))
  const bytes = await readFile(resolve(here, '../wasm/pkg/wasm_api_bg.wasm'))
  await init({ module_or_path: bytes })
  vi.stubGlobal(
    'ResizeObserver',
    class {
      observe() {}
      unobserve() {}
      disconnect() {}
    },
  )
  // jsdom lays nothing out, so it has no scrollIntoView (the Outliner's).
  Element.prototype.scrollIntoView = () => {}
  vi.spyOn(window, 'open').mockImplementation(() => null)
})

beforeEach(() => {
  localStorage.clear()
  setShowWelcome(false)
  probe.refused.length = 0
  probe.runExtra = null
})

afterEach(() => {
  act(() => getBusy()?.cancel())
})

afterAll(() => {
  vi.restoreAllMocks()
  vi.unstubAllGlobals()
})

describe('every live command completes while the document is held (D4)', () => {
  it('has a probe that sees a refusal, caught or not', async () => {
    await heldApp()
    const held = probe.scene as Scene
    try {
      held.begin_sketch_on_plane(0, 0, 0, 0, 0, 1)
    } catch {
      /* swallowed, as the app swallows some */
    }
    expect(probe.refused).toEqual(['begin_sketch_on_plane'])
  })

  it('runs more than a handful of commands', () => {
    // Not vacuous: the camera tools and views alone are most of this.
    expect(live.length).toBeGreaterThan(25)
    expect(live).toEqual(expect.arrayContaining(['tool-orbit', 'view-top', 'zoom-extents', 'open-settings']))
  })

  it.each(live)('%s raises no DocumentBusy through the funnel', async (id) => {
    const view = await heldApp()
    let thrown: string | null = null
    try {
      act(() => probe.runExtra!(id))
    } catch (err) {
      thrown = String(err)
    }
    await settle()
    expect({ thrown, refused: [...new Set(probe.refused)] }).toEqual({ thrown: null, refused: [] })
    expect(view.container.firstChild).not.toBeNull()
    expect(getBusy()).not.toBeNull()
  })
})
