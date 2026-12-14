/**
 * A busy hold that begins AFTER the person has started an action and while a
 * prompt of that action is up (docs lost-actions, review findings D1, D2, D3,
 * D5). The three awaited prompts are the unsaved-changes dialog, the Open
 * picker and the STL units dialog. When the prompt resolves with the document
 * held, nothing loads, no DocumentBusy refusal or error toast follows the
 * click, and the busy notice pulses (the person is told why, once).
 *
 * D5 is the other way round: Library "Save a copy" and the Fillet card's
 * "Save profile" only write the Library, so they work during a hold.
 *
 * App is mounted over the real compiled kernel and the real Viewport (only the
 * WebGL renderer is a stub), as in `App.busyFloor.test.tsx`.
 */
import { readFile } from 'node:fs/promises'
import { dirname, resolve } from 'node:path'
import { fileURLToPath } from 'node:url'
import { act, fireEvent, render, waitFor } from '@testing-library/react'
import { afterAll, afterEach, beforeAll, beforeEach, describe, expect, it, vi } from 'vitest'
import init, { Scene, version } from './wasm/pkg/wasm_api.js'
import { getBusy, getBusyPulse } from './api/busyState'
import { setShowWelcome } from './settings/welcomeScreen'
import { builtInProfileItem } from './library/libraryModel'
import { resetFilletSettingsForTest, setFilletProfile } from './tools/filletSettings'

/* eslint-disable @typescript-eslint/no-explicit-any */
const probe = vi.hoisted(() => ({
  refused: [] as string[],
  scene: null as any,
  rail: null as any,
  menu: null as any,
  tree: null as any,
  tags: null as any,
  materials: null as any,
  components: null as any,
  purge: null as null | (() => void),
  library: null as any,
  updateBar: null as any,
  welcome: null as any,
  /** The open ConfirmDialog's props. */
  confirm: null as any,
  /** What the fake library store reads. */
  libraryBytes: new Uint8Array() as Uint8Array,
  apiRef: null as any,
  /** Calls that leave the page or drive the viewport. */
  calls: [] as string[],
  walled: new Set<string>(),
  /** Scene calls that load or import a document, refused or not. */
  loads: [] as string[],
  openAny: null as null | (() => Promise<unknown>),
  openForImport: null as null | (() => Promise<unknown>),
  openAnyCalls: 0,
  openForImportCalls: 0,
  saveProfile: null as null | (() => void),
}))

/** `scene`, recording every DocumentBusy it raises. */
function probed<T extends object>(scene: T): T {
  return new Proxy(scene, {
    get(target, key) {
      const value: unknown = Reflect.get(target, key, target)
      if (typeof value !== 'function' || key === 'constructor' || typeof key !== 'string') return value
      return (...args: unknown[]) => {
        if (/^(load|import)/.test(key)) probe.loads.push(key)
        try {
          const out: unknown = value.apply(target, args)
          if (typeof out === 'string' && out.includes('"DocumentBusy"')) probe.refused.push(key)
          return out
        } catch (err) {
          const e = err as { name?: string; message?: string; code?: string }
          if (`${e?.name} ${e?.message} ${e?.code} ${String(err)}`.includes('DocumentBusy')) probe.refused.push(key)
          throw err
        }
      }
    },
  })
}

vi.mock('./wasm/loader', () => ({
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

vi.mock('./preview', async (importOriginal) => {
  const actual = await importOriginal<typeof import('./preview')>()
  return { ...actual, actionAllowed: (id: string) => !probe.walled.has(id) && actual.actionAllowed(id) }
})

// Each of these records the props App hands the component, then renders it.
vi.mock('./panels/ToolRail', async (importOriginal) => {
  const actual = await importOriginal<typeof import('./panels/ToolRail')>()
  const { createElement } = await import('react')
  return { ...actual, ToolRail: (p: any) => ((probe.rail = p), createElement(actual.ToolRail, p)) }
})
vi.mock('./panels/LibraryDialog', async (importOriginal) => {
  const actual = await importOriginal<typeof import('./panels/LibraryDialog')>()
  const { createElement } = await import('react')
  return { ...actual, LibraryDialog: (p: any) => ((probe.library = p), createElement(actual.LibraryDialog, p)) }
})
vi.mock('./viewport/Viewport', async (importOriginal) => {
  const actual = await importOriginal<typeof import('./viewport/Viewport')>()
  const { createElement } = await import('react')
  return {
    ...actual,
    default: (p: any) => {
      probe.apiRef = p.apiRef
      // Marks the viewport's container (the drop surface) without a box of its own.
      return createElement(
        'div',
        { 'data-testid': 'vp-host', style: { display: 'contents' } },
        createElement(actual.default, p),
      )
    },
  }
})
vi.mock('./io/libraryStore', async (importOriginal) => {
  const actual = await importOriginal<typeof import('./io/libraryStore')>()
  const store = {
    available: () => true,
    folderInfo: async () => ({ path: null }),
    list: async () => [],
    read: async () => {
      probe.calls.push('library.read')
      return probe.libraryBytes
    },
    write: async () => void probe.calls.push('library.write'),
    remove: async () => void probe.calls.push('library.remove'),
    readThumbnail: async () => null,
    writeThumbnail: async () => {},
    reveal: async () => {},
    itemPath: async () => null,
    nameForPath: async () => null,
    capabilities: () => ({ canReveal: false, canChooseFolder: false, canDownload: true }),
    webStorage: async () => ({ mode: 'browser' as const, needsReconnect: false }),
    readSources: async () => null,
    writeSources: async () => {},
    readSourceCache: async () => null,
    writeSourceCache: async () => {},
    removeSourceCache: async () => {},
    subscribe: () => () => {},
    subscribeSources: () => () => {},
    editingNames: async () => [],
  }
  return { ...actual, libraryStore: () => store }
})

vi.mock('./io/fileHost', async (importOriginal) => {
  const actual = await importOriginal<typeof import('./io/fileHost')>()
  return {
    ...actual,
    makeFileHost: () => ({
      open: vi.fn(async () => null),
      save: vi.fn(async () => null),
      saveAs: vi.fn(async () => null),
      exportBinary: vi.fn(async () => null),
      writeTo: vi.fn(async () => {}),
      openAny: async () => {
        probe.openAnyCalls++
        return (await probe.openAny?.()) ?? null
      },
      openForImport: async () => {
        probe.openForImportCalls++
        return (await probe.openForImport?.()) ?? null
      },
    }),
  }
})
vi.mock('./library/useProfileSections', async (importOriginal) => {
  const actual = await importOriginal<typeof import('./library/useProfileSections')>()
  return {
    ...actual,
    useProfileSections: (o: Parameters<typeof actual.useProfileSections>[0]) => {
      probe.saveProfile = o.onSave
      return actual.useProfileSections(o)
    },
  }
})

import App from './App'

const settle = (ms = 50) => act(() => new Promise<void>((r) => setTimeout(r, ms)))

async function mountApp(): Promise<void> {
  render(<App />)
  await waitFor(() => expect(window.__hew_test?.isReady()).toBe(true), { timeout: 15_000 })
  await waitFor(() => expect(probe.rail?.onRunExtra).toBeDefined())
}

/** A document with something in it, so New/Open/Import ask about unsaved changes. */
async function dirtyApp(): Promise<void> {
  await mountApp()
  act(() => void window.__hew_test!.drawBox([0, 0, 0], [1, 1, 0], 1))
  await settle()
}

function hold(): Promise<void> {
  act(() => void window.__hew_test!.beginCompound('Hold'))
  expect(getBusy()).not.toBeNull()
  return settle()
}

function dialogNamed(label: RegExp): HTMLElement | null {
  return (
    [...document.querySelectorAll<HTMLElement>('[role="dialog"], [role="alertdialog"]')].find((d) =>
      label.test(d.getAttribute('aria-label') ?? ''),
    ) ?? null
  )
}

async function waitForDialog(label: RegExp): Promise<HTMLElement> {
  await waitFor(() => expect(dialogNamed(label), `no dialog ${String(label)}`).not.toBeNull())
  return dialogNamed(label)!
}

function buttonIn(dialog: HTMLElement, label: RegExp): HTMLButtonElement {
  const b = [...dialog.querySelectorAll<HTMLButtonElement>('button')].find((x) => label.test(x.textContent?.trim() ?? ''))
  expect(b, `no button ${String(label)}`).toBeDefined()
  return b!
}

const toasts = () => [...document.querySelectorAll('[data-testid="toast"]')].map((t) => t.textContent)

function hewPick() {
  const bytes: Uint8Array = new Scene().save()
  return { kind: 'hew' as const, name: 'other.hew', bytes, handle: 'other.hew' }
}
const stlPick = () => ({ kind: 'stl' as const, name: 'part.stl', bytes: new Uint8Array([1, 2, 3]) })

/** What must be true after a prompt resolved onto a held document: it was
 *  told once, and nothing loaded, was refused, or was reported as a failure. */
function expectStoppedWithNotice(pulsesBefore: number, stateBefore: string) {
  expect.soft(getBusyPulse(), 'the notice pulses').toBeGreaterThan(pulsesBefore)
  expect.soft(document.querySelector('[data-testid="busy-notice"]')?.getAttribute('data-pulse')).not.toBe('0')
  expect.soft(probe.loads, 'nothing loads or imports').toEqual([])
  expect.soft(probe.refused, 'no DocumentBusy refusal').toEqual([])
  expect.soft(toasts(), 'no toast after the click').toEqual([])
  expect.soft(window.__hew_test!.getStateHash()).toBe(stateBefore)
}

beforeAll(async () => {
  const here = dirname(fileURLToPath(import.meta.url))
  await init({ module_or_path: await readFile(resolve(here, './wasm/pkg/wasm_api_bg.wasm')) })
  vi.stubGlobal(
    'ResizeObserver',
    class {
      observe() {}
      unobserve() {}
      disconnect() {}
    },
  )
  Element.prototype.scrollIntoView = () => {}
})

beforeEach(() => {
  localStorage.clear()
  setShowWelcome(false)
  probe.refused.length = 0
  probe.calls.length = 0
  probe.loads.length = 0
  probe.walled.clear()
  probe.openAny = null
  probe.openForImport = null
  probe.openAnyCalls = 0
  probe.openForImportCalls = 0
  probe.saveProfile = null
  for (const k of ['rail', 'library'] as const) probe[k] = null
  vi.spyOn(window, 'open').mockImplementation(() => null)
  vi.spyOn(HTMLInputElement.prototype, 'click').mockImplementation(() => {})
  vi.stubGlobal('fetch', async () => ({ ok: false, status: 404, arrayBuffer: async () => new ArrayBuffer(0), json: async () => ({}) }))
})

afterEach(() => {
  act(() => getBusy()?.cancel())
  resetFilletSettingsForTest()
  vi.restoreAllMocks()
})

afterAll(() => {
  vi.unstubAllGlobals()
})

// ---------------------------------------------------------------- D1

describe('busy begins while the unsaved-changes dialog is up (D1)', () => {
  it.each([
    ['New', 'new'],
    ['Open', 'open'],
    ['Import', 'import'],
  ] as const)("%s: Don't Save then stops with the notice", async (_name, id) => {
    probe.openAny = async () => hewPick()
    probe.openForImport = async () => stlPick()
    await dirtyApp()
    act(() => probe.rail.onRunExtra(id))
    const dialog = await waitForDialog(/unsaved changes/i)
    await hold()
    const stateBefore = window.__hew_test!.getStateHash()
    const pulses = getBusyPulse()
    probe.loads.length = 0
    act(() => void fireEvent.click(buttonIn(dialog, /^Don.t Save$/)))
    await settle(200)
    expectStoppedWithNotice(pulses, stateBefore)
    // The picker is not even opened for a document that cannot be replaced.
    expect(probe.openAnyCalls + probe.openForImportCalls).toBe(0)
    expect(dialogNamed(/STL import units/i)).toBeNull()
  })
})

describe('the probes see a real load (control)', () => {
  it('Open with a dirty document and no hold: Don\'t Save loads the picked file', async () => {
    probe.openAny = async () => hewPick()
    await dirtyApp()
    act(() => probe.rail.onRunExtra('open'))
    const dialog = await waitForDialog(/unsaved changes/i)
    act(() => void fireEvent.click(buttonIn(dialog, /^Don.t Save$/)))
    await waitFor(() => expect(probe.loads).toContain('load'))
    expect(probe.refused).toEqual([])
  })
})

// ---------------------------------------------------------------- D2

describe('busy begins while the Open picker is up (D2)', () => {
  it('a file picked afterwards is not loaded, and the notice pulses', async () => {
    let pick!: (p: unknown) => void
    probe.openAny = () => new Promise((r) => (pick = r))
    await mountApp()
    act(() => probe.rail.onRunExtra('open'))
    await waitFor(() => expect(probe.openAnyCalls).toBe(1))
    await hold()
    const stateBefore = window.__hew_test!.getStateHash()
    const pulses = getBusyPulse()
    probe.loads.length = 0
    await act(async () => pick(hewPick()))
    await settle(200)
    expectStoppedWithNotice(pulses, stateBefore)
  })

  it('a non-.hew file picked afterwards is not imported either', async () => {
    let pick!: (p: unknown) => void
    probe.openAny = () => new Promise((r) => (pick = r))
    await mountApp()
    act(() => probe.rail.onRunExtra('open'))
    await waitFor(() => expect(probe.openAnyCalls).toBe(1))
    await hold()
    const stateBefore = window.__hew_test!.getStateHash()
    const pulses = getBusyPulse()
    probe.loads.length = 0
    await act(async () => pick(stlPick()))
    await settle(200)
    expect(dialogNamed(/STL import units/i), 'no units question for a file that cannot be imported').toBeNull()
    expectStoppedWithNotice(pulses, stateBefore)
  })
})

// ---------------------------------------------------------------- D3

describe('busy begins while the STL units dialog is up (D3)', () => {
  it.each([
    ['Import', 'import'],
    ['Open', 'open'],
  ] as const)('%s: choosing units afterwards imports nothing and pulses', async (_name, id) => {
    probe.openAny = async () => stlPick()
    probe.openForImport = async () => stlPick()
    await mountApp()
    act(() => probe.rail.onRunExtra(id))
    const dialog = await waitForDialog(/STL import units/i)
    await hold()
    const stateBefore = window.__hew_test!.getStateHash()
    const pulses = getBusyPulse()
    probe.loads.length = 0
    act(() => void fireEvent.click(buttonIn(dialog, /^Import$/)))
    await settle(200)
    expectStoppedWithNotice(pulses, stateBefore)
  })
})

// ---------------------------------------------------------------- D5

describe('Library writes stay live during a hold (D5)', () => {
  it.each([['during a hold', true], ['free (control)', false]])('Library "Save a copy" of a built-in profile %s opens its prompt and writes the Library', async (_n, held) => {
    await mountApp()
    if (held) await hold()
    const pulses = getBusyPulse()
    probe.calls.length = 0
    act(() => probe.library.onSaveProfileCopy(builtInProfileItem('builtin:ogee', 'Ogee')))
    const dialog = await waitForDialog(/save profile/i)
    expect(getBusyPulse(), 'not answered with the notice').toBe(pulses)
    act(() => void fireEvent.click(buttonIn(dialog, /^Save$/)))
    await waitFor(() => expect(probe.calls).toContain('library.write'))
    expect(getBusyPulse(), 'not answered with the notice').toBe(pulses)
    expect(probe.refused).toEqual([])
  })

  it.each([['during a hold', true], ['free (control)', false]])('Fillet "Save profile" with a built-in profile %s opens its prompt and writes the Library', async (_n, held) => {
    await mountApp()
    setFilletProfile({ kind: 'shape', id: 'builtin:ogee', name: 'Ogee', shape: {} })
    await settle()
    if (held) await hold()
    const pulses = getBusyPulse()
    probe.calls.length = 0
    expect(probe.saveProfile).not.toBeNull()
    act(() => probe.saveProfile!())
    const dialog = await waitForDialog(/save profile/i)
    expect(getBusyPulse(), 'not answered with the notice').toBe(pulses)
    act(() => void fireEvent.click(buttonIn(dialog, /^Save$/)))
    await waitFor(() => expect(probe.calls).toContain('library.write'))
    expect(getBusyPulse(), 'not answered with the notice').toBe(pulses)
    expect(probe.refused).toEqual([])
  })
})
