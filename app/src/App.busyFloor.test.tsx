/**
 * The floor under every busy control (docs lost-actions D21 to D23, D30):
 * whatever route a command takes while a plugin holds the document, a
 * blocked one pulses the busy notice and does nothing, and a live one runs.
 * App is mounted over the real compiled kernel and the real Viewport (only
 * the WebGL renderer is a stub). The routes are the funnel, the keymap
 * dispatcher, the handlers App hands straight to its menus and panels, the
 * welcome list and file drops. The desktop shell's routes are in
 * `App.busyFloorTauri.test.tsx`.
 *
 * "Does nothing" is read four ways: the kernel's state hash and history, the
 * selection and active tool, the DOM outside the notice, and a record of
 * calls that leave the page (file pickers, new tabs, library storage,
 * viewport commands). Every scene call answered with `DocumentBusy` is
 * recorded too, swallowed or not.
 */
import { readFile } from 'node:fs/promises'
import { dirname, resolve } from 'node:path'
import { fileURLToPath } from 'node:url'
import { act, fireEvent, render, waitFor } from '@testing-library/react'
import { afterAll, afterEach, beforeAll, beforeEach, describe, expect, it, vi } from 'vitest'
import init, { Scene, version } from './wasm/pkg/wasm_api.js'
import { getBusy, getBusyPulse, setBusy } from './api/busyState'
import { setShowWelcome } from './settings/welcomeScreen'
import { allCommandIds } from './test/commandIds'
import { busyClass } from './busy/commandClass'
import { chordFromEvent, chordToString, parseChord } from './keymap/chord'
import { commandForChord, defaultKeymapBindings } from './keymap/keymap'
import { TOOL_ACTIONS } from './tools/toolActions'
import { actionAllowed, toolAllowed } from './preview'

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
  unwalled: new Set<string>(),
}))

/** `scene`, recording every DocumentBusy it raises. */
function probed<T extends object>(scene: T): T {
  return new Proxy(scene, {
    get(target, key) {
      const value: unknown = Reflect.get(target, key, target)
      if (typeof value !== 'function' || key === 'constructor' || typeof key !== 'string') return value
      return (...args: unknown[]) => {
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
  return { ...actual, actionAllowed: (id: string) => !probe.walled.has(id) && (probe.unwalled.has(id) || actual.actionAllowed(id)) }
})

// Each of these records the props App hands the component, then renders it.
vi.mock('./panels/ToolRail', async (importOriginal) => {
  const actual = await importOriginal<typeof import('./panels/ToolRail')>()
  const { createElement } = await import('react')
  return { ...actual, ToolRail: (p: any) => ((probe.rail = p), createElement(actual.ToolRail, p)) }
})
vi.mock('./panels/MenuBar', async (importOriginal) => {
  const actual = await importOriginal<typeof import('./panels/MenuBar')>()
  const { createElement } = await import('react')
  return { ...actual, MenuBar: (p: any) => ((probe.menu = p), createElement(actual.MenuBar, p)) }
})
vi.mock('./panels/DocumentTree', async (importOriginal) => {
  const actual = await importOriginal<typeof import('./panels/DocumentTree')>()
  const { createElement } = await import('react')
  return { ...actual, DocumentTree: (p: any) => ((probe.tree = p), createElement(actual.DocumentTree, p)) }
})
vi.mock('./panels/TagsPanel', async (importOriginal) => {
  const actual = await importOriginal<typeof import('./panels/TagsPanel')>()
  const { createElement } = await import('react')
  return { ...actual, TagsPanel: (p: any) => ((probe.tags = p), createElement(actual.TagsPanel, p)) }
})
vi.mock('./panels/MaterialPalette', async (importOriginal) => {
  const actual = await importOriginal<typeof import('./panels/MaterialPalette')>()
  const { createElement } = await import('react')
  return { ...actual, MaterialPalette: (p: any) => ((probe.materials = p), createElement(actual.MaterialPalette, p)) }
})
vi.mock('./panels/ComponentsPanel', async (importOriginal) => {
  const actual = await importOriginal<typeof import('./panels/ComponentsPanel')>()
  const { createElement } = await import('react')
  return {
    ...actual,
    ComponentsPanel: (p: any) => ((probe.components = p), createElement(actual.ComponentsPanel, p)),
    PurgeUnusedButton: (p: any) => ((probe.purge = p.onClick), createElement(actual.PurgeUnusedButton, p)),
  }
})
vi.mock('./panels/LibraryDialog', async (importOriginal) => {
  const actual = await importOriginal<typeof import('./panels/LibraryDialog')>()
  const { createElement } = await import('react')
  return { ...actual, LibraryDialog: (p: any) => ((probe.library = p), createElement(actual.LibraryDialog, p)) }
})
vi.mock('./panels/LibraryUpdateBar', async (importOriginal) => {
  const actual = await importOriginal<typeof import('./panels/LibraryUpdateBar')>()
  const { createElement } = await import('react')
  return { ...actual, LibraryUpdateBar: (p: any) => ((probe.updateBar = p), createElement(actual.LibraryUpdateBar, p)) }
})
vi.mock('./panels/WelcomeScreen', async (importOriginal) => {
  const actual = await importOriginal<typeof import('./panels/WelcomeScreen')>()
  const { createElement } = await import('react')
  return { ...actual, WelcomeScreen: (p: any) => ((probe.welcome = p), createElement(actual.WelcomeScreen, p)) }
})
vi.mock('./panels/ConfirmDialog', async (importOriginal) => {
  const actual = await importOriginal<typeof import('./panels/ConfirmDialog')>()
  const { createElement } = await import('react')
  return { ...actual, ConfirmDialog: (p: any) => ((probe.confirm = p), createElement(actual.ConfirmDialog, p)) }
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

import App from './App'

const settle = (ms = 50) => act(() => new Promise<void>((r) => setTimeout(r, ms)))

const VIEWPORT_COMMANDS = [
  'zoomExtents', 'setStandardView', 'goHomeView', 'toggleProjection', 'toggleFlyLatched', 'toggleFirstPerson',
  'runUndo', 'runRedo', 'selectAll', 'invertSelection', 'resetAxes', 'toggleSectionActive',
  'deleteAllGuides', 'runBoolean', 'runGroup', 'runUngroup', 'runReparent', 'runDelete',
  'runMakeComponent', 'runPlaceInstance', 'runExplodeInstance', 'runMakeUnique', 'runFlipAlong',
  'armLibraryPlacement', 'exportGlb',
] as const

interface Things {
  boxA: string
  boxB: string
  grouped: string
  material: string
  used: string
  component: string
}

/** Draws a document in which every command has something to act on: boxes (one
 *  selected, one grouped), a tag, materials, a component, a Scene, a section
 *  plane, a clipboard and both undo and redo steps; and opens the tray
 *  sections so their panels are mounted. */
async function freeApp(): Promise<Things> {
  render(<App />)
  await waitFor(() => expect(window.__hew_test?.isReady()).toBe(true), { timeout: 15_000 })
  await waitFor(() => expect(probe.rail?.onRunExtra).toBeDefined())
  const h = window.__hew_test!
  let things!: Things
  act(() => {
    const boxA = h.drawBox([0, 0, 0], [1, 1, 0], 1)
    const boxB = h.drawBox([2, 0, 0], [3, 1, 0], 1)
    const boxC = h.drawBox([4, 0, 0], [5, 1, 0], 1)
    const boxD = h.drawBox([6, 0, 0], [7, 1, 0], 1)
    h.groupNodes([{ kind: 'object', id: boxC }])
    const boxE = h.drawBox([8, 0, 0], [9, 1, 0], 1)
    const made = h.makeComponent([boxE])
    const used = h.addMaterial('Used', 10, 20, 30, 255)
    h.paintObject(boxD, used)
    const material = h.addMaterial('Spare', 200, 20, 30, 255)
    probe.scene.add_node_tag(0, BigInt(boxA), 'Walls')
    h.addScene('One')
    h.setSectionPlane({ origin: [0, 0, 0.5], normal: [0, 0, 1], active: true })
    things = { boxA, boxB, grouped: boxC, material, used, component: made.component }
  })
  await settle()
  act(() => probe.apiRef.current.refreshScene())
  for (const id of ['toggle-materials', 'toggle-components', 'toggle-tags', 'toggle-scenes']) {
    act(() => probe.rail.onRunExtra(id))
  }
  act(() => h.selectObjects([things.boxA]))
  act(() => probe.rail.onRunExtra('edit-copy'))
  // One step to redo.
  act(() => void h.drawBox([10, 0, 0], [11, 1, 0], 1))
  act(() => h.undo())
  act(() => h.selectObjects([things.boxA]))
  await settle()
  return things
}

/** Opens the harness compound that holds the document, then starts recording. */
async function hold(): Promise<void> {
  act(() => void window.__hew_test!.beginCompound('Hold'))
  expect(getBusy()).not.toBeNull()
  await settle()
  const api = probe.apiRef.current
  for (const name of VIEWPORT_COMMANDS) {
    const real = api[name]
    if (typeof real !== 'function') continue
    api[name] = (...args: unknown[]) => {
      probe.calls.push(`viewport.${name}`)
      return real(...args)
    }
  }
  // Nothing the app does on its own may be blamed on a command.
  expect(probe.refused).toEqual([])
  probe.calls.length = 0
}

async function heldApp(prepare?: (things: Things) => void | Promise<void>): Promise<Things> {
  const things = await freeApp()
  await prepare?.(things)
  await settle()
  await hold()
  return things
}

function domOutsideNotice(): string {
  const body = document.body.cloneNode(true) as HTMLElement
  body.querySelectorAll('[data-testid="busy-notice"]').forEach((n) => n.remove())
  return body.innerHTML
}

function snapshot() {
  const h = window.__hew_test!
  return {
    state: h.getStateHash(),
    undo: h.getUndoDepth(),
    redo: h.getRedoDepth(),
    selection: h.getSelection(),
    tool: probe.rail.activeTool as string,
    dialogs: [...document.querySelectorAll('[role="dialog"], [role="alertdialog"]')].map(
      (d) => d.getAttribute('aria-label') ?? d.textContent?.slice(0, 40),
    ),
    dom: domOutsideNotice(),
  }
}

/** Runs `attempt` and reports everything it did. */
async function outcome(attempt: () => unknown) {
  const before = snapshot()
  const pulses = getBusyPulse()
  probe.calls.length = 0
  let thrown: string | null = null
  try {
    act(() => void attempt())
  } catch (err) {
    thrown = String(err)
  }
  await settle()
  const after = snapshot()
  const changed = (Object.keys(before) as (keyof typeof before)[]).filter(
    (k) => JSON.stringify(before[k]) !== JSON.stringify(after[k]),
  )
  return {
    pulsed: getBusyPulse() > pulses,
    refused: [...new Set(probe.refused)],
    thrown,
    changed,
    calls: [...probe.calls],
  }
}

/** A blocked attempt: answered by the pulse, and nothing else happened. */
const BLOCKED = { pulsed: true, refused: [], thrown: null, changed: [], calls: [] }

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
  probe.walled.clear()
  for (const k of ['rail', 'menu', 'tree', 'tags', 'materials', 'components', 'purge', 'library', 'updateBar', 'welcome', 'confirm'] as const) {
    probe[k] = null
  }
  vi.spyOn(window, 'open').mockImplementation(() => {
    probe.calls.push('window.open')
    return null
  })
  vi.spyOn(HTMLInputElement.prototype, 'click').mockImplementation(function (this: HTMLInputElement) {
    if (this.type === 'file') probe.calls.push('file picker')
  })
  vi.spyOn(HTMLAnchorElement.prototype, 'click').mockImplementation(() => void probe.calls.push('download'))
  vi.stubGlobal('fetch', async (url: unknown) => {
    probe.calls.push(`fetch ${String(url)}`)
    return { ok: false, status: 404, arrayBuffer: async () => new ArrayBuffer(0), json: async () => ({}) }
  })
})

afterEach(() => {
  act(() => getBusy()?.cancel())
  vi.restoreAllMocks()
})

afterAll(() => {
  vi.unstubAllGlobals()
})

// ---------------------------------------------------------------- the ids

const ALL = [...allCommandIds()]
const BLOCKED_IDS = ALL.filter((id) => busyClass(id) === 'blocked')
const LIVE_IDS = ALL.filter((id) => busyClass(id) === 'live' && !id.startsWith('plugin-toolbar:'))

/** The stand-in a prefix family has in the inventory, made to name something real. */
function payloadFor(id: string, things: Things): string {
  if (id === 'jump-node:x') return `jump-node:object:${things.boxB}`
  if (id === 'jump-tag:x') return 'jump-tag:Walls'
  if (id === 'insert-library:x') return 'insert-library:Models/chair.hew'
  return id
}

const funnel = (id: string) => probe.rail.onRunExtra(id)

/** What shows that a live command ran. */
function ranCheck(id: string): () => Promise<void> {
  const flips = (prop: string) => {
    const before = probe.menu[prop]
    expect(typeof before).toBe('boolean')
    return async () => expect(probe.menu[prop]).toBe(!before)
  }
  const calls = (call: string) => async () => expect(probe.calls).toContain(call)
  const dialogs = () => document.querySelectorAll('[role="dialog"]').length
  const opensDialog = () => {
    const before = dialogs()
    return async () => void (await waitFor(() => expect(dialogs()).toBeGreaterThan(before)))
  }
  const tool = TOOL_ACTIONS.find((a) => a.id === id)
  if (tool !== undefined) return async () => expect(probe.rail.activeTool).toBe(tool.tool)
  if (id.startsWith('view-')) return calls(id === 'view-home' ? 'viewport.goHomeView' : 'viewport.setStandardView')
  switch (id) {
    case 'zoom-extents': return calls('viewport.zoomExtents')
    case 'toggle-parallel-projection': return calls('viewport.toggleProjection')
    case 'toggle-fly': return calls('viewport.toggleFlyLatched')
    case 'toggle-first-person': return calls('viewport.toggleFirstPerson')
    case 'toggle-grid': return flips('showGrid')
    case 'toggle-guides': return flips('showGuides')
    case 'toggle-xray': return flips('xray')
    case 'toggle-wireframe': return flips('wireframe')
    case 'toggle-tangent-edges': return flips('showTangentEdges')
    case 'toggle-part-axes': return flips('showPartAxes')
    case 'toggle-realistic-materials': return flips('showRealisticMaterials')
    case 'scenes-transitions': return flips('sceneTransitionsChecked')
    case 'toggle-model-info': return flips('showModelInfo')
    case 'toggle-object-info': return flips('showObjectInfo')
    case 'toggle-materials': return flips('showMaterials')
    case 'toggle-components': return flips('showComponents')
    case 'toggle-tags': return flips('showTags')
    case 'toggle-scenes': return flips('showScenes')
    case 'toggle-changes': return flips('showChanges')
    case 'toggle-tray': return flips('showTray')
    case 'toggle-compact-rail': return flips('compactRail')
    case 'toggle-dock': return flips('showDock')
    case 'toggle-debug-log': return flips('showDebugLog')
    case 'open-library':
    case 'toggle-library': return async () => expect(probe.menu.showLibrary).toBe(true)
    // Plugins are off until switched on, so the wall would drop the command
    // before the busy check, which is what is under test here.
    case 'open-plugins':
      probe.unwalled.add(id)
      return async () => expect(probe.menu.showLibrary).toBe(true)
    case 'open-settings':
    case 'report-bug':
    case 'sent-reports':
    case 'open-palette': return opensDialog()
    case 'open-guide': return calls('window.open')
    case 'model-health': {
      const before = domOutsideNotice()
      return async () => expect(domOutsideNotice()).not.toBe(before)
    }
    default:
      throw new Error(`no way to tell that the live command "${id}" ran; add one`)
  }
}

async function expectRan(id: string, run: () => void): Promise<void> {
  const check = ranCheck(id)
  const pulses = getBusyPulse()
  probe.calls.length = 0
  act(() => run())
  await settle()
  await check()
  expect({ pulsed: getBusyPulse() > pulses, refused: probe.refused }).toEqual({ pulsed: false, refused: [] })
}

// ---------------------------------------------------------------- the harness itself

describe('the observations', () => {
  it('stay still when nothing is attempted', async () => {
    await heldApp()
    expect(await outcome(() => {})).toEqual({ ...BLOCKED, pulsed: false })
  })

  it('see a refusal the app swallows', async () => {
    await heldApp()
    try {
      probe.scene.begin_sketch_on_plane(0, 0, 0, 0, 0, 1)
    } catch {
      /* swallowed */
    }
    expect(probe.refused).toEqual(['begin_sketch_on_plane'])
  })
})

// ---------------------------------------------------------------- the funnel

describe('the funnel (D21)', () => {
  it.each(BLOCKED_IDS)('%s pulses and does nothing', async (id) => {
    const things = await heldApp()
    const payload = payloadFor(id, things)
    // A command the Preview wall withholds from this build is dropped before
    // the busy check: nothing happens and nothing pulses.
    const expected = actionAllowed(payload) ? BLOCKED : { ...BLOCKED, pulsed: false }
    expect(await outcome(() => funnel(payload))).toEqual(expected)
  })

  it.each(LIVE_IDS)('%s runs', async (id) => {
    await heldApp()
    await expectRan(id, () => funnel(id))
  })

  it('drops what the Preview wall withholds before it looks at busy', async () => {
    await heldApp()
    await settle(300)
    probe.walled.add('edit-delete')
    expect(await outcome(() => funnel('edit-delete'))).toEqual({ ...BLOCKED, pulsed: false })
    probe.walled.clear()
    expect(await outcome(() => funnel('edit-delete'))).toEqual(BLOCKED)
  })

  it('takes a plugin toolbar toggle before the busy check', async () => {
    await heldApp()
    const got = await outcome(() => funnel('plugin-toolbar:org.hew3d.harness:main'))
    expect(got).toMatchObject({ pulsed: false, refused: [], thrown: null })
  })

  // The old allow-list named ids the shell never sends. They are unknown ids
  // now, so blocked like any other (D3).
  it.each(['app-settings', 'help-guide'])('%s has no exemption left', async (id) => {
    await heldApp()
    expect(await outcome(() => funnel(id))).toEqual(BLOCKED)
  })

  it.each(['edit-delete', 'new', 'tool-line', 'draw-3d-text'])(
    '%s is blocked by the scene alone, with the busy store empty (D5)',
    async (id) => {
      await heldApp()
      act(() => setBusy(null))
      await settle()
      expect(probe.scene.busy()).toBe(true)
      expect(await outcome(() => funnel(id))).toEqual(BLOCKED)
    },
  )
})

// ---------------------------------------------------------------- the keyboard

/** The keydown a chord stands for (Windows/Linux, as jsdom is). */
function keyEvent(text: string): KeyboardEventInit {
  const chord = parseChord(text, false)!
  const named: Record<string, string> = { ',': 'Comma', '/': 'Slash', '=': 'Equal', '\\': 'Backslash' }
  let key = chord.key
  let code = named[key] ?? key
  if (/^[A-Z]$/.test(key)) {
    code = `Key${key}`
    key = chord.shift ? key : key.toLowerCase()
  } else if (/^[0-9]$/.test(key)) {
    code = `Digit${key}`
  } else if (key === 'Space') {
    key = ' '
    code = 'Space'
  }
  const init = { key, code, ctrlKey: chord.ctrl, shiftKey: chord.shift, altKey: chord.alt, metaKey: chord.meta }
  const back = chordFromEvent(init as KeyboardEvent, false)
  if (back === null || chordToString(back) !== chordToString(chord)) throw new Error(`bad event for ${text}`)
  return init
}

const BINDINGS = Object.entries(defaultKeymapBindings()).flatMap(([id, chords]) =>
  chords.map((chord) => ({ id, chord })),
)
const press = (chord: string) => fireEvent.keyDown(document.body, keyEvent(chord))

describe('the keymap dispatcher (D21)', () => {
  it('has a binding to press for blocked and for live commands', () => {
    expect(BINDINGS.filter((b) => busyClass(b.id) === 'blocked').length).toBeGreaterThan(30)
    expect(BINDINGS.filter((b) => busyClass(b.id) === 'live').length).toBeGreaterThan(5)
    for (const b of BINDINGS) expect(commandForChord(chordToString(parseChord(b.chord, false)!))).toBe(b.id)
  })

  it.each(BINDINGS.filter((b) => busyClass(b.id) === 'blocked'))(
    '$chord ($id) pulses and does nothing',
    async ({ chord }) => {
      await heldApp()
      expect(await outcome(() => press(chord))).toEqual(BLOCKED)
    },
  )

  it.each(BINDINGS.filter((b) => busyClass(b.id) === 'live'))('$chord ($id) runs', async ({ id, chord }) => {
    await heldApp()
    await expectRan(id, () => void press(chord))
  })
})

// ---------------------------------------------------------------- App's own handlers

/** The handlers App gives straight to its menu bar, rail and panels. Each is
 *  called as that control would call it, whether or not the control would be
 *  disabled: this is the floor under the controls. */
const HANDLERS: Array<[string, (t: Things) => unknown]> = [
  ['File ▸ New', () => probe.menu.onNew()],
  ['File ▸ Open', () => probe.menu.onOpen()],
  ['File ▸ Open Recent', () => probe.menu.onOpenRecent('/models/a.hew')],
  ['File ▸ Save', () => probe.menu.onSave()],
  ['File ▸ Save As', () => probe.menu.onSaveAs()],
  ['File ▸ Revert to Saved', () => probe.menu.onRevertToSaved()],
  ['File ▸ Import', () => probe.menu.onImport()],
  ['File ▸ Import Image', () => probe.menu.onImportImage()],
  ['File ▸ Export', () => probe.menu.onExport()],
  ['File ▸ Print', () => probe.menu.onPrint()],
  ['File ▸ Save to Library', () => probe.menu.onSaveToLibrary()],
  ['File ▸ Purge Unused', () => probe.menu.onPurgeUnused()],
  ['Draw ▸ 3D Text', () => probe.menu.onDrawText()],
  ['Edit ▸ Undo', () => probe.menu.onUndo()],
  ['Edit ▸ Redo', () => probe.menu.onRedo()],
  ['Edit ▸ Delete', () => probe.menu.onDelete()],
  ['Edit ▸ Delete Guides', () => probe.menu.onDeleteGuides()],
  ['Edit ▸ Group (menu action)', () => probe.menu.onEditAction('edit-group')],
  ['Draw ▸ Rectangle', () => probe.menu.onSelectTool('Rectangle')],
  ['Tools ▸ Fillet', () => probe.menu.onSelectTool('Fillet')],
  ['Tools ▸ Bend', () => probe.menu.onSelectDeformMode('bend')],
  ['Scenes ▸ Add', () => probe.menu.onScenesAdd()],
  ['Scenes ▸ Update', () => probe.menu.onScenesUpdate()],
  ['Scenes ▸ Next', () => probe.menu.onScenesNext()],
  ['Scenes ▸ Previous', () => probe.menu.onScenesPrevious()],
  ['View ▸ Axes', () => probe.menu.onToggleAxes()],
  ['View ▸ Reset Axes', () => probe.menu.onResetAxes()],
  ['View ▸ Section Cut', () => probe.menu.onToggleSectionActive()],
  ['tool rail: Line', () => probe.rail.onSelectTool('Line')],
  ['Outliner: hide', (t) => probe.tree.onToggleHidden({ kind: 'object', id: BigInt(t.boxB) })],
  ['Outliner: hide all', (t) => probe.tree.onSetHiddenMany([{ kind: 'object', id: BigInt(t.boxB) }], true)],
  ['Outliner: drag out of a group', (t) => probe.tree.onReparent([{ kind: 'object', id: BigInt(t.grouped) }], undefined)],
  ['Outliner: unlock', (t) => probe.tree.onUnlock({ kind: 'object', id: BigInt(t.boxB) })],
  ['Tags: show or hide', () => probe.tags.onToggleTagPath(['Walls'])],
  ['Tags: rename', () => probe.tags.onRenameTag(['Walls'], 'Doors')],
  ['Tags: delete', () => probe.tags.onDeleteTag(['Walls'])],
  ['Materials: pick (arms Paint)', (t) => probe.materials.onSelectMaterial(BigInt(t.material))],
  ['Materials: rename', (t) => probe.materials.onRenameMaterial(BigInt(t.material), 'Other')],
  ['Materials: delete unused', (t) => probe.materials.onDeleteMaterial(BigInt(t.material))],
  ['Materials: delete used', (t) => probe.materials.onDeleteMaterial(BigInt(t.used))],
  ['Materials: Save to Library', (t) => probe.materials.onSaveToLibrary(BigInt(t.material))],
  ['Components: rename', (t) => probe.components.onRenameComponent(BigInt(t.component), 'Chair')],
  ['Components: delete', (t) => probe.components.onDeleteComponent(BigInt(t.component))],
  ['Components: Purge Unused', () => probe.purge!()],
  ['Library bar: Update all', () => probe.updateBar.onUpdateAll()],
]

/** A Library item and its bytes, as the Library dialog would hand them over. */
function libraryItem(category: 'material' | 'component', t: Things): [object, Uint8Array] {
  const id = '11111111-1111-4111-8111-111111111111'
  const meta = { id, name: 'Chair', category }
  const bytes: Uint8Array =
    category === 'material'
      ? probe.scene.extract_material_item(BigInt(t.material), JSON.stringify(meta))
      : probe.scene.extract_document_item(JSON.stringify(meta))
  return [
    {
      file: { fileName: `Models/${meta.name}.hew`, size: bytes.length, mtimeMs: 0 },
      displayName: meta.name,
      category,
      meta,
      contentHash: 'hash',
    },
    bytes,
  ]
}

describe('App’s own handlers (D21, D23)', () => {
  it.each(HANDLERS)('%s pulses and does nothing', async (_name, invoke) => {
    const things = await heldApp()
    // A tool the Preview wall withholds is never selected, busy or not.
    const withheld = _name === 'Tools ▸ Fillet' && !toolAllowed('Fillet')
    expect(await outcome(() => invoke(things))).toEqual(withheld ? { ...BLOCKED, pulsed: false } : BLOCKED)
  })

  it.each([
    ['insert', 'component', 'onInsert'],
    ['open as document', 'component', 'onOpenAsDocument'],
    ['edit', 'component', 'onEdit'],
    ['paint with', 'material', 'onPaintWith'],
    ['add to palette', 'material', 'onAddToPalette'],
    ['use profile', 'component', 'onUseProfile'],
  ] as const)('Library: %s pulses and does nothing', async (_name, category, handler) => {
    let args!: [object, Uint8Array]
    await heldApp((t) => {
      args = libraryItem(category, t)
    })
    expect(await outcome(() => probe.library[handler](...args))).toEqual(BLOCKED)
  })
})

/** The confirm button of the open dialog labelled `label`. */
function dialogButton(label: RegExp): HTMLButtonElement {
  const button = [...document.querySelectorAll<HTMLButtonElement>('[role="dialog"] button')].find((b) =>
    label.test(b.textContent?.trim() ?? ''),
  )
  expect(button, `no button ${String(label)}`).toBeDefined()
  return button!
}

/** A confirmation open when the run starts: its confirm button is disabled
 *  with the reason (D17), and the handler behind it, reached anyway, pulses
 *  and writes nothing (D21). The dialog itself may stay or close. */
async function expectConfirmInert(label: RegExp) {
  const button = dialogButton(label)
  expect.soft(button.disabled, 'confirm button disabled').toBe(true)
  expect.soft(button.title, 'confirm button reason').toBe('Waiting for Hold to finish')
  const got = await outcome(() => probe.confirm.onConfirm())
  expect(got).toMatchObject({ pulsed: true, refused: [], thrown: null, calls: [] })
  expect(got.changed.filter((k) => k !== 'dom' && k !== 'dialogs')).toEqual([])
}

describe('a prompt opened before the hold cannot write during it', () => {
  async function opened(open: (t: Things) => void) {
    await heldApp(async (t) => {
      act(() => open(t))
      await settle()
    })
  }

  it('Purge Unused', async () => {
    await opened(() => probe.menu.onPurgeUnused())
    await expectConfirmInert(/^Purge$/)
  })

  it('Delete material', async () => {
    await opened((t) => probe.materials.onDeleteMaterial(BigInt(t.used)))
    await expectConfirmInert(/^Delete$/)
  })

  it('Delete definition', async () => {
    await opened((t) => probe.components.onDeleteComponent(BigInt(t.component)))
    await expectConfirmInert(/^Delete$/)
  })

  it('Revert to Saved', async () => {
    await opened(() => probe.menu.onRevertToSaved())
    await expectConfirmInert(/^Revert$/)
  })

  it('Save back to Library', async () => {
    // An item to edit, made in a scene of its own so the window stays pristine.
    const source = new Scene()
    const material = source.add_material('Oak', 150, 100, 60, 255)
    const id = '22222222-2222-4222-8222-222222222222'
    probe.libraryBytes = source.extract_material_item(material, JSON.stringify({ id, name: 'Oak', category: 'material' }))
    render(<App />)
    await waitFor(() => expect(window.__hew_test?.isReady()).toBe(true), { timeout: 15_000 })
    act(() =>
      probe.library.onEdit({
        file: { fileName: 'Materials/Oak.hew', size: probe.libraryBytes.length, mtimeMs: 0 },
        displayName: 'Oak',
        category: 'material',
        meta: { id, name: 'Oak', category: 'material' },
        contentHash: 'hash',
      }),
    )
    await settle(200)
    // The item is not in the (empty) listing, so Save asks before recreating it.
    act(() => void window.__hew_test!.drawBox([0, 0, 0], [1, 1, 0], 1))
    await settle()
    act(() => void probe.menu.onSave())
    await waitFor(() => expect(document.body.textContent).toContain('This Library item is gone'))
    await hold()
    await expectConfirmInert(/^Save back to Library$/)
  })

  it('the Save to Library name prompt', async () => {
    await opened(() => probe.menu.onSaveToLibrary())
    const button = dialogButton(/^Save/)
    const disabled = button.disabled
    const got = await outcome(() => fireEvent.click(button))
    expect(got).toEqual({ ...BLOCKED, pulsed: !disabled })
  })
})

// ---------------------------------------------------------------- the welcome list (D22)

describe('the welcome list (D22)', () => {
  it.each([
    ['Open', () => probe.welcome.onOpen()],
    ['a recent file', () => probe.welcome.onOpenRecent('/models/a.hew')],
    ['a sample', () => probe.welcome.onOpenSample({ file: 'chair.hew', title: 'Chair' })],
    [
      'a browser recent',
      () => {
        const bytes: Uint8Array = probe.scene.save()
        probe.welcome.onOpenWebRecent({ name: 'old.hew', bytes, format: 'hew' })
      },
    ],
  ] as const)('%s pulses and opens nothing', async (_name, choose) => {
    setShowWelcome(true)
    await heldApp()
    await waitFor(() => expect(probe.welcome).not.toBeNull())
    const got = await outcome(choose)
    // The welcome screen may close; the document must not change.
    expect(got).toMatchObject({ pulsed: true, refused: [], thrown: null, calls: [] })
    expect(got.changed.filter((k) => k !== 'dom' && k !== 'dialogs')).toEqual([])
  })
})

// ---------------------------------------------------------------- drops (D30)

const dropSurface = () => document.querySelector('[data-testid="vp-host"]')!.parentElement!

function dragOf(name: string, bytes: Uint8Array = new Uint8Array([1, 2, 3])) {
  const file = new File([bytes as BlobPart], name)
  const read = vi.fn(async () => bytes.buffer as ArrayBuffer)
  Object.defineProperty(file, 'arrayBuffer', { value: read })
  const dataTransfer = {
    files: [file],
    items: [{ kind: 'file', type: '', getAsFile: () => file }],
    types: ['Files'],
    dropEffect: 'none',
  }
  return { dataTransfer, read }
}

describe('a file dragged over the window while busy (D30)', () => {
  const names = ['model.hew', 'house.skp', 'part.stl', 'photo.png']

  it('shows no cue for a file it can open when free', async () => {
    await freeApp()
    const { dataTransfer } = dragOf('model.hew')
    fireEvent.dragEnter(dropSurface(), { dataTransfer })
    fireEvent.dragOver(dropSurface(), { dataTransfer })
    expect(dropSurface().getAttribute('data-drop-cue')).toBeNull()
  })

  it.each(names)('%s: not-allowed cue and cursor, gone when the drag leaves', async (name) => {
    await heldApp()
    const { dataTransfer } = dragOf(name)
    fireEvent.dragEnter(dropSurface(), { dataTransfer })
    fireEvent.dragOver(dropSurface(), { dataTransfer })
    expect(dropSurface().getAttribute('data-drop-cue')).toBe('not-allowed')
    expect((dropSurface() as HTMLElement).style.cursor).toBe('not-allowed')
    fireEvent.dragLeave(dropSurface(), { dataTransfer })
    expect(dropSurface().getAttribute('data-drop-cue')).toBeNull()
  })

  it.each(names)('%s: the drop pulses and does nothing', async (name) => {
    await heldApp()
    const { dataTransfer, read } = dragOf(name)
    expect(await outcome(() => fireEvent.drop(dropSurface(), { dataTransfer }))).toEqual(BLOCKED)
    expect(read).not.toHaveBeenCalled()
    expect(dropSurface().getAttribute('data-drop-cue')).toBeNull()
  })
})
