/**
 * App with the Settings page open (design docs: section 5's state matrix,
 * D17 to D19, D26 to D31, D38). (Mock setup from App.pluginDoors.test.tsx.)
 */

import { render, screen, fireEvent, waitFor, within, act, createEvent } from '@testing-library/react'
import { afterEach, describe, expect, it, vi, beforeEach } from 'vitest'
import { settingsInstaller } from './plugins/settingsPluginsKit'

const seam = vi.hoisted(() => {
  return {
    inst: null as unknown,
    tauri: false,
    windows: false,
    mac: false,
    listeners: new Map<string, (e: { payload: string }) => void>(),
    close: null as null | ((e: { preventDefault(): void }) => Promise<void>),
    closed: 0,
    viewport: null as null | Record<string, any>,
    api: {
      armImagePlacement: vi.fn(),
      setFramingInset: vi.fn(),
      refreshScene: vi.fn(),
      notifyLoaded: vi.fn(),
      zoomExtents: vi.fn(),
      toggleFlyLatched: vi.fn(),
      setFlyLatched: vi.fn(),
      armLibraryPlacement: vi.fn(),
      runUndo: vi.fn(),
      runMakeUnique: vi.fn(),
    },
    /** The desktop shell's file drops, and what reading a dropped path gives. */
    drop: null as null | ((e: { payload: Record<string, unknown> }) => void),
    /** The steps a lock toast offers, in place of reading the scene's locks. */
    lockSteps: null as null | { action: string; node: { kind: string; id: bigint } }[],
    file: { open: vi.fn(async () => null), save: vi.fn(async () => null), saveAs: vi.fn(async () => null), openAny: vi.fn(async () => null) },
    invoke: vi.fn(async (cmd: string, _args?: unknown): Promise<unknown> =>
      cmd === 'get_server_setting' ? { mode: 'cloud', origin: 'https://hew3d.com', uploadKey: '' } : undefined,
    ),
  }
})

const menubar = () => within(screen.getByTestId('menu-bar'))

const mockScene = {
  drain_events: () => '[]',
  busy: () => false,
  history_generation: vi.fn(() => 5n),
  // Events (docs/agents/HEW_API.md §4.5): the units mirror and the
  // document lifecycle notes.
  set_display_units: vi.fn(),
  set_ui_context: vi.fn(),
  // Selection and view state (docs/agents/HEW_API.md §7): the mirrors the
  // bus reads.
  set_ui_selection: vi.fn(),
  set_ui_isolation: vi.fn(),
  note_tool_changed: vi.fn(),
  note_document_event: vi.fn(),
  document_id: vi.fn(() => undefined),
  ensure_document_id: vi.fn(() => '00000000-0000-4000-8000-000000000000'),
  object_ids: () => new BigUint64Array(),
  group_ids: () => new BigUint64Array(),
  instance_ids: () => new BigUint64Array(),
  sketch_ids: () => new BigUint64Array(),
  top_level_nodes: (): { kind: string; id: bigint }[] => [],
  object_name: () => undefined as string | undefined,
  group_name: () => undefined as string | undefined,
  instance_name: () => undefined as string | undefined,
  node_tags: () => [] as string[],
  tag_meta_paths: () => [] as string[],
  tag_meta_hidden: () => new Uint8Array(),
  set_tag_hidden: vi.fn(),
  user_hidden_kinds: () => new Uint8Array(),
  user_hidden_ids: () => new BigUint64Array(),
  node_user_hidden: () => false,
  set_node_user_hidden: vi.fn(),
  object_solid: () => true,
  // Model Health (status badge / Outliner icons): an all-solid, empty summary.
  // (The full health_report_json is the panel's, read only while its window is open.)
  health_summary_json: () =>
    '{"counts":{"objects":0,"solids":0,"flat_sheets":0,"bent_sheets":0,"cappable":0,"holes":0,"mixed":0,"non_manifold":0},"open":[]}',
  can_scene_undo: () => false,
  can_scene_redo: () => false,
  // Lane C (docs/design/v1.1-cycle.md): this mock is not a real, stateful
  // kernel document, so `at_saved_mark` statically mirrors the OLD
  // unconditional "any mutation dirties" behavior every test here already
  // assumes — `handleDocumentChanged` only reads it after a real mutation
  // fired (never on mount), so `false` here reproduces the pre-Lane-C
  // `afterMutation` latch exactly. Save-flow specifics (mark_saved actually
  // clearing dirty) are covered by documentSession.test.ts and the E2E
  // dirty-state spec, not here — no test in this file exercises Save.
  at_saved_mark: () => false,
  mark_saved: vi.fn(),
  // `.skp` document source (crash-recovery persistence): none for these tests.
  skp_source: vi.fn(() => undefined),
  set_skp_source: vi.fn(),
  commit_skp_save: vi.fn(),
  undo_depth: () => 0,
  redo_depth: () => 0,
  history_entries_json: () => JSON.stringify({ undo: [], redo: [], savedDepth: null }),
  geo_reference_json: () => 'null',
  // save() is called once to snapshot the blank scene for "New" resets.
  save: () => new Uint8Array(),
  load: vi.fn(),
  // Camera persistence (docs/design/camera.md §5) — no saved view by
  // default, so load falls back to the pre-existing default framing.
  camera_state: () => undefined,
  set_camera_state: vi.fn(),
  view_style_json: () => undefined,
  set_view_style_axes: vi.fn(),
  node_parent: () => undefined as bigint | undefined,
  material_ids: () => new BigUint64Array(),
  material_info: () => undefined,
  material_texture_bytes: () => undefined,
  set_torture_mode: vi.fn(),
  component_member_objects: () => new BigUint64Array(),
  // v1.1 assets lane: material/definition rename+delete, purge unused.
  set_material_name: vi.fn(),
  delete_material: vi.fn(),
  material_usage: () => 0,
  unused_materials: () => new BigUint64Array(),
  component_ids: () => new BigUint64Array(),
  delete_definition: vi.fn(),
  definition_usage: () => 0,
  render_definition_thumbnail: () => undefined as Uint8Array | undefined,
  unused_definitions: () => new BigUint64Array(),
  purge_unused: vi.fn().mockReturnValue({ materials: () => 0, definitions: () => 0 }),
  // Object Info's Bounding Box row (objectBounds.worldBoundsForSelection) reads
  // per-object render meshes; a mesh-less stub keeps it a no-op here.
  object_mesh: () => ({ positions: () => new Float32Array(), free: () => {} }),
  instance_pose: () => undefined as Float64Array | undefined,
  node_leaf_objects: () => new BigUint64Array(),
  // Object Info's Materials row: nothing painted by default.
  object_materials: () => new BigUint64Array(),
  instance_expanded_members: () => new BigUint64Array(),
  set_hidden: vi.fn(),
  group_members: () => [] as { kind: string; id: bigint }[],
  component_name: () => undefined as string | undefined,
  instance_def: () => undefined as bigint | undefined,
  add_node_tag: vi.fn(),
  remove_node_tag: vi.fn(),
  set_node_name: vi.fn(),
  add_material: vi.fn(),
  add_texture_material: vi.fn(),
  set_object_material: vi.fn(),
  import_skp: vi.fn(() => ({
    objects_created: 0,
    lines_added: 0,
    watertight: 0,
    leaky: 0,
    health: { objects: 0, solids: 0, flat_sheets: 0, bent_sheets: 0, cappable: 0, holes: 0, mixed: 0, non_manifold: 0, seam_families: 0 },
    skipped: [] as { name: string; reason: string }[],
    textures_missing: [] as string[],
    warnings: [] as string[],
  })),
  import_stl: vi.fn(() => ({
    objects_created: 0,
    lines_added: 0,
    watertight: 0,
    leaky: 0,
    health: { objects: 0, solids: 0, flat_sheets: 0, bent_sheets: 0, cappable: 0, holes: 0, mixed: 0, non_manifold: 0, seam_families: 0 },
    skipped: [] as { name: string; reason: string }[],
    textures_missing: [] as string[],
    warnings: [] as string[],
  })),
}


vi.mock('./wasm/loader', () => ({
  loadKernel: vi.fn(() =>
    Promise.resolve({
      version: () => '0.1.0-test',
      demo_mesh: vi.fn(),
      newScene: () => mockScene,
    }),
  ),
}))

vi.mock('./wasm/kernelMemory', () => ({
  kernelMemoryBytes: vi.fn((): number | null => null),
  setKernelMemory: vi.fn(),
}))

// The Viewport records the props App gives it and hands App a fake API.
vi.mock('./viewport/Viewport', () => ({
  default: vi.fn((props: Record<string, any>) => {
    seam.viewport = props
    if (props.apiRef !== undefined)
      // Any other method App calls while a document loads is a no-op.
      props.apiRef.current = new Proxy(seam.api, {
        get: (api, name) => (name in api ? api[name as keyof typeof api] : () => undefined),
      })
    return <div data-testid="viewport-stub" />
  }),
}))

// The browser's downscale (createImageBitmap + canvas) is not in jsdom; the
// test stands in for it and asserts what App asks of it.
const browserImageResizer = vi.fn()
vi.mock('./tools/imageResizer', () => ({
  browserImageResizer: (...args: unknown[]) => browserImageResizer(...args),
}))

const openImageMock = vi.fn()
vi.mock('./io/fileHost', async (importOriginal) => {
  const actual = await importOriginal<typeof import('./io/fileHost')>()
  return {
    ...actual,
    get isTauri() {
      return seam.tauri || actual.isTauri
    },
    makeFileHost: () => ({
      ...seam.file,
      openForImport: vi.fn(),
      openImage: openImageMock,
      exportBinary: vi.fn(),
    }),
  }
})

vi.mock('./io/recoveryStore', async (importOriginal) => {
  const actual = await importOriginal<typeof import('./io/recoveryStore')>()
  return {
    ...actual,
    makeRecoveryStore: () => ({
      write: async () => {},
      list: async () => [],
      claim: async () => null,
      clear: async () => {},
      discardAll: async () => {},
      writeSource: async () => {},
    }),
  }
})

vi.mock('./plugins/installer', async (importOriginal) => {
  const actual = await importOriginal<typeof import('./plugins/installer')>()
  return { ...actual, pluginInstaller: () => seam.inst }
})
// The Library's Plugins side and the plugin host are stand-ins: these tests
// are about the doors, not what is behind them.
vi.mock('./plugins/loaderRoots', async (importOriginal) => {
  const actual = await importOriginal<typeof import('./plugins/loaderRoots')>()
  return {
    ...actual,
    loadPluginHost: async () => () => () => {},
    pluginsSide: {
      label: 'Plugins',
      searchPlaceholder: 'Search plugins…',
      Side: () => <div data-testid="plugins-side-stub" />,
    },
  }
})
// Model Health's own contents read far more of the scene than these tests give.
vi.mock('./panels/ModelHealthPanel', async (importOriginal) => ({
  ...(await importOriginal<typeof import('./panels/ModelHealthPanel')>()),
  ModelHealthPanel: () => <div data-testid="model-health-stub" />,
}))
vi.mock('./lock/lockModel', async (importOriginal) => {
  const actual = await importOriginal<typeof import('./lock/lockModel')>()
  return {
    ...actual,
    lockToastSteps: (...args: Parameters<typeof actual.lockToastSteps>) => seam.lockSteps ?? actual.lockToastSteps(...args),
  }
})
vi.mock('./platform', async (importOriginal) => {
  const actual = await importOriginal<typeof import('./platform')>()
  return {
    ...actual,
    get isMac() {
      return seam.mac || actual.isMac
    },
    get isWindows() {
      return seam.windows || actual.isWindows
    },
  }
})
vi.mock('@tauri-apps/api/core', async (importOriginal) => ({
  ...(await importOriginal<typeof import('@tauri-apps/api/core')>()),
  invoke: seam.invoke,
}))
vi.mock('@tauri-apps/api/event', async (importOriginal) => ({
  ...(await importOriginal<typeof import('@tauri-apps/api/event')>()),
  listen: async () => () => {},
}))
vi.mock('@tauri-apps/api/webviewWindow', () => ({
  getCurrentWebviewWindow: () => ({
    label: 'main',
    listen: async (name: string, handler: (e: { payload: string }) => void) => {
      seam.listeners.set(name, handler)
      return () => {}
    },
  }),
}))
vi.mock('@tauri-apps/api/webview', () => ({
  getCurrentWebview: () => ({
    onDragDropEvent: async (handler: (e: { payload: Record<string, unknown> }) => void) => {
      seam.drop = handler
      return () => {}
    },
  }),
}))
vi.mock('@tauri-apps/api/window', () => ({
  getCurrentWindow: () => ({
    label: 'main',
    setTitle: async () => {},
    close: async () => void seam.closed++,
    destroy: async () => {},
    onFocusChanged: async () => () => {},
    onCloseRequested: async (handler: (e: { preventDefault(): void }) => Promise<void>) => {
      seam.close = handler
      return () => {}
    },
  }),
  getAllWindows: async () => [],
}))
vi.mock('@tauri-apps/plugin-opener', () => ({ openUrl: vi.fn(async () => {}) }))

vi.mock('./io/recents', () => ({
  listRecents: vi.fn(async () => []),
  recordRecent: vi.fn(async () => undefined),
}))

import App from './App'
import { setShowWelcome } from './settings/welcomeScreen'
import { setTrayLayout, getTrayLayout, DEFAULT_TRAY_LAYOUT } from './settings/trayLayout'
import { getShowWelcome } from './settings/welcomeScreen'
import { resetAllChords, setChords } from './keymap/keymap'
import { setBusy } from './api/busyState'

beforeEach(() => {
  vi.clearAllMocks()
  seam.inst = settingsInstaller().inst
  Object.assign(seam, { tauri: false, windows: false, mac: false, close: null, closed: 0, drop: null, lockSteps: null })
  seam.listeners.clear()
  resetAllChords()
  setTrayLayout(DEFAULT_TRAY_LAYOUT)
  setShowWelcome(false)
  history.replaceState(null, '')
  Object.defineProperty(window, 'innerWidth', { configurable: true, writable: true, value: 1280 })
})
afterEach(() => {
  act(() => setBusy(null))
  document.body.querySelectorAll('[data-test-sheet]').forEach((e) => e.remove())
})

async function app() {
  render(<App />)
  await waitFor(() => screen.getByTitle('Rectangle (R)'), { timeout: 2000 })
}

const page = () => screen.queryByRole('dialog', { name: 'Settings' })
const gear = () => screen.getByRole('button', { name: 'Settings' })
const libraryDialog = () => screen.queryByRole('dialog', { name: 'Library' })
const press = (key: string, init: KeyboardEventInit = {}, target: Element = document.activeElement ?? document.body) =>
  fireEvent.keyDown(target, { key, ...init })
const settingsChord = (target?: Element) => press(',', { code: 'Comma', ctrlKey: true }, target)

async function openPage() {
  fireEvent.click(gear())
  await waitFor(() => expect(page()).toBeInTheDocument())
  return page()!
}
const goTo = (id: string) => fireEvent.click(document.getElementById(`settings-nav-${id}`)!)
const currentPage = () => document.querySelector('[id^="settings-nav-"][aria-current="page"]')?.id
const back = () => fireEvent.click(document.querySelector('[data-settings-back]')!)

/** The z-index an element is drawn at: its nearest ancestor that sets one. */
function zOf(el: Element): number {
  for (let at: Element | null = el; at !== null; at = at.parentElement) {
    const z = (at as HTMLElement).style.zIndex
    if (z !== '') return Number(z)
  }
  return 0
}

const UNSUPPORTED = 'Hew cannot open this kind of file.'
const NOTICE = 'Plugins are installed from the Library.'
const file = (name: string) => new File([new Uint8Array([1, 2, 3])], name)

function dropOn(target: Element, files: File[]) {
  const ev = createEvent.drop(target, { dataTransfer: { files, items: [], types: ['Files'] } })
  Object.defineProperty(ev, 'clientX', { value: 120 })
  Object.defineProperty(ev, 'clientY', { value: 80 })
  fireEvent(target, ev)
  return ev
}

/** A PNG header 40 x 30 pixels: all Place Image reads. */
function picture(name = 'plan.png'): File {
  const bytes = new Uint8Array(33)
  bytes.set([0x89, 0x50, 0x4e, 0x47, 0x0d, 0x0a, 0x1a, 0x0a, 0, 0, 0, 13, 0x49, 0x48, 0x44, 0x52])
  bytes.set([0, 0, 0, 40, 0, 0, 0, 30, 8, 6], 16)
  return new File([bytes], name, { type: 'image/png' })
}
const hold = () => act(() => setBusy({ plugin: 'com.example.parts', pluginName: null, label: null, startedAt: 0, cancel: () => {} }))
const settle = () => act(async () => void (await new Promise((r) => setTimeout(r, 50))))
const openComponent = () => act(() => seam.viewport!.onSessionChange([{ node: { kind: 'instance', id: 1n }, label: 'Chair' }]))
const COMPONENT_OPEN = /component/i

const dirty = () => act(() => void seam.viewport!.onDocumentChanged?.())
const unsavedPrompt = () => screen.queryByRole('dialog', { name: 'Unsaved changes' })

// This test must be first: the remembered page lasts as long as the window.
describe('the page shown', () => {
  it('is General the first time, then the last one, and no sub-page', async () => {
    await app()
    await openPage()
    expect(currentPage()).toBe('settings-nav-general')
    goTo('view')
    back()
    await openPage()
    expect(currentPage()).toBe('settings-nav-view')
    goTo('shortcuts')
    fireEvent.click(document.querySelector('[data-settings-category="draw"]')!)
    back()
    await openPage()
    expect(currentPage()).toBe('settings-nav-shortcuts')
    expect(document.querySelector('[data-settings-category="draw"]')).not.toBeNull()
    expect(document.querySelector('[data-settings-command]')).toBeNull()
  })
})

describe('ways in and out', () => {
  it.each([
    ['the web', { tauri: false }],
    ['the Linux desktop', { tauri: true }],
    ['the Windows desktop', { tauri: true, windows: true }],
  ])('the gear and the shortcut open the page on %s, never the settings window', async (_n, platform) => {
    Object.assign(seam, platform)
    await app()
    await openPage()
    expect(page()).toHaveAttribute('data-settings-page')
    back()
    expect(page()).toBeNull()
    settingsChord()
    await waitFor(() => expect(page()).toBeInTheDocument())
    expect(seam.invoke.mock.calls.map((c) => c[0])).not.toContain('open_settings_window')
  })

  it('on the macOS desktop opens the separate window', async () => {
    Object.assign(seam, { tauri: true, mac: true })
    await app()
    act(() => void seam.listeners.get('menu-action')!({ payload: 'open-settings' }))
    await waitFor(() => expect(seam.invoke.mock.calls.map((c) => c[0])).toContain('open_settings_window'))
    expect(page()).toBeNull()
  })

  it('opens from the palette', async () => {
    await app()
    press('k', { code: 'KeyK', ctrlKey: true })
    fireEvent.change(screen.getByPlaceholderText(/search tools, actions, help/i), { target: { value: 'settings' } })
    fireEvent.click(within(screen.getByRole('dialog')).getByText('Settings…'))
    await waitFor(() => expect(page()).toBeInTheDocument())
  })

  it('closes on the Settings shortcut from a text field', async () => {
    await app()
    await openPage()
    const box = document.getElementById('settings-search') as HTMLInputElement
    box.focus()
    settingsChord(box)
    expect(page()).toBeNull()
  })

  it('closes on Esc', async () => {
    await app()
    await openPage()
    press('Escape')
    expect(page()).toBeNull()
  })
})

describe('the keyboard belongs to the page (D30)', () => {
  it('leaves the tool, the document and the view alone', async () => {
    await app()
    await openPage()
    const tool = seam.viewport!.activeTool
    const tray = JSON.stringify(getTrayLayout())
    dirty()
    for (const [key, init] of [
      ['l', { code: 'KeyL' }],
      ['r', { code: 'KeyR' }],
      ['Delete', { code: 'Delete' }],
      ['PageDown', { code: 'PageDown' }],
      ['s', { code: 'KeyS', ctrlKey: true }],
      ['o', { code: 'KeyO', ctrlKey: true }],
      ['n', { code: 'KeyN', ctrlKey: true }],
      ['I', { code: 'KeyI', ctrlKey: true, shiftKey: true }],
    ] as const) press(key, init)
    expect(seam.viewport!.activeTool).toBe(tool)
    expect(JSON.stringify(getTrayLayout())).toBe(tray)
    expect(seam.file.openAny).not.toHaveBeenCalled()
    // No save, open or unsaved-changes dialog: the page is the only one.
    expect(screen.getAllByRole('dialog')).toEqual([page()])
    // The same key acts once the page is gone.
    back()
    press('r', { code: 'KeyR' })
    expect(seam.viewport!.activeTool).not.toBe(tool)
  })

  it('opens the palette from a text field, and runs a chosen command after closing', async () => {
    await app()
    await openPage()
    const box = document.getElementById('settings-search') as HTMLInputElement
    box.focus()
    press('k', { code: 'KeyK', ctrlKey: true }, box)
    const input = screen.getByPlaceholderText(/search tools, actions, help/i)
    expect(zOf(input)).toBeGreaterThan(zOf(page()!))
    fireEvent.change(input, { target: { value: 'zoom extents' } })
    const palette = screen.getAllByRole('dialog').find((d) => d.contains(input))!
    fireEvent.click(within(palette).getByText('Zoom Extents'))
    expect(page()).toBeNull()
    await waitFor(() => expect(seam.api.zoomExtents).toHaveBeenCalled())
  })

  it('does nothing for Settings chosen from the palette', async () => {
    await app()
    await openPage()
    press('k', { code: 'KeyK', ctrlKey: true })
    const input = screen.getByPlaceholderText(/search tools, actions, help/i)
    fireEvent.change(input, { target: { value: 'settings' } })
    const palette = screen.getAllByRole('dialog').find((d) => d.contains(input))!
    fireEvent.click(within(palette).getByText('Settings…'))
    expect(page()).toBeInTheDocument()
  })

  it('closes the window on the Close Window shortcut (desktop)', async () => {
    seam.tauri = true
    await app()
    // The desktop default is bound when the keymap module loads, as web here.
    act(() => setChords('close', ['Mod+W']))
    await openPage()
    press('w', { code: 'KeyW', ctrlKey: true })
    await waitFor(() => expect(seam.closed).toBe(1))
  })

  it('ends Fly', async () => {
    await app()
    act(() => seam.viewport!.onFlyChange({ mode: 'latched', speedText: '', locked: false, canLock: false }))
    await openPage()
    expect(seam.api.setFlyLatched.mock.calls.concat(seam.api.toggleFlyLatched.mock.calls).length).toBeGreaterThan(0)
    for (const [on] of seam.api.setFlyLatched.mock.calls) expect(on).toBe(false)
  })
})

describe('what is drawn above the page (D19)', () => {
  it('shows the Save prompt above it on a close request, and Cancel leaves it open', async () => {
    seam.tauri = true
    await app()
    await waitFor(() => expect(seam.close).not.toBeNull())
    dirty()
    await openPage()
    act(() => void seam.close!({ preventDefault() {} }))
    await waitFor(() => expect(unsavedPrompt()).toBeInTheDocument())
    expect(zOf(unsavedPrompt()!)).toBeGreaterThan(zOf(page()!))
    fireEvent.click(within(unsavedPrompt()!).getByRole('button', { name: 'Cancel' }))
    await waitFor(() => expect(unsavedPrompt()).toBeNull())
    expect(page()).toBeInTheDocument()
  })

  it('opens beneath a dialog that is already up', async () => {
    seam.tauri = true
    await app()
    await waitFor(() => expect(seam.close).not.toBeNull())
    dirty()
    act(() => void seam.close!({ preventDefault() {} }))
    await waitFor(() => expect(unsavedPrompt()).toBeInTheDocument())
    act(() => void seam.listeners.get('menu-action')!({ payload: 'open-settings' }))
    await waitFor(() => expect(page()).toBeInTheDocument())
    expect(zOf(unsavedPrompt()!)).toBeGreaterThan(zOf(page()!))
  })

  it('shows toasts above it, over the plugin windows’ layer', async () => {
    await app()
    const el = await openPage()
    dropOn(el, [file('notes.zzz')])
    expect(zOf(await screen.findByText(UNSUPPORTED))).toBeGreaterThan(zOf(el))
    expect(zOf(el)).toBeGreaterThan(99)
  })
})

describe('arrivals that need the window (D31)', () => {
  it('takes a dropped model: Settings closes and the file opens', async () => {
    await app()
    const el = await openPage()
    const ev = dropOn(el, [file('model.hew')])
    expect(ev.defaultPrevented).toBe(true)
    await waitFor(() => expect(mockScene.load).toHaveBeenCalledTimes(1))
    expect(page()).toBeNull()
  })

  it('stays open for a file that does not open', async () => {
    await app()
    const el = await openPage()
    expect(dropOn(el, [file('notes.zzz')]).defaultPrevented).toBe(true)
    expect(await screen.findByText(UNSUPPORTED)).toBeInTheDocument()
    expect(page()).toBeInTheDocument()
  })

  it('accepts the drag, so the browser does not navigate to the file', async () => {
    await app()
    const el = await openPage()
    expect(fireEvent.dragOver(el, { dataTransfer: { types: ['Files'], files: [], items: [] } })).toBe(false)
  })

  it('stays open for a drop while a plugin command holds the document', async () => {
    await app()
    const el = await openPage()
    act(() => setBusy({ plugin: 'com.example.parts', pluginName: null, label: null, startedAt: 0, cancel: () => {} }))
    dropOn(el, [file('model.hew')])
    await act(async () => void (await new Promise((r) => setTimeout(r, 50))))
    expect(page()).toBeInTheDocument()
    expect(mockScene.load).not.toHaveBeenCalled()
  })

  it('stays open for a plugin package; Open Plugins closes it and opens the Library', async () => {
    await app()
    const el = await openPage()
    dropOn(el, [file('tool.hewplugin')])
    const notice = await screen.findByText(NOTICE)
    expect(page()).toBeInTheDocument()
    expect(zOf(notice)).toBeGreaterThan(zOf(el))
    fireEvent.click(screen.getByRole('button', { name: 'Open Plugins' }))
    await waitFor(() => expect(libraryDialog()).toBeInTheDocument())
    expect(page()).toBeNull()
  })

  it('closes for a file opened from the operating system', async () => {
    seam.tauri = true
    await app()
    await waitFor(() => expect(seam.listeners.has('menu-open-path')).toBe(true))
    await openPage()
    act(() => void seam.listeners.get('menu-open-path')!({ payload: '/x/model.hew' }))
    await waitFor(() => expect(page()).toBeNull())
  })

  it.each([
    { action: 'review' },
    { action: 'insert', fileName: 'chair.hew' },
    { action: 'open', fileName: 'chair.hew' },
    { action: 'edit', fileName: 'chair.hew' },
    { action: 'paint', fileName: 'oak.hew' },
    { action: 'use-profile', fileName: 'ogee.hew' },
  ])('closes for the Library window’s $action', async (payload) => {
    seam.tauri = true
    await app()
    await waitFor(() => expect(seam.listeners.has('library-action')).toBe(true))
    await openPage()
    act(() => void seam.listeners.get('library-action')!({ payload: JSON.stringify(payload) }))
    await waitFor(() => expect(page()).toBeNull())
  })

  it('opens the Library from Sources without ever closing one already open', async () => {
    await app()
    fireEvent.click(screen.getByRole('button', { name: 'Library' }))
    await openPage()
    goTo('library')
    fireEvent.click(document.getElementById('settings-library-sources')!)
    expect(page()).toBeNull()
    expect(screen.getAllByRole('dialog', { name: 'Library' })).toHaveLength(1)
  })

  it.each([
    ['report-bug', /report/i],
    ['sent-reports', /report/i],
  ])('%s closes Settings and opens its dialog', async (part, name) => {
    await app()
    await openPage()
    goTo('about')
    fireEvent.click(document.querySelector(`[data-settings-about="${part}"]`)!)
    expect(page()).toBeNull()
    expect(await screen.findByRole('dialog', { name })).toBeInTheDocument()
  })

  it('keeps Settings open for Hew Help', async () => {
    const open = vi.spyOn(window, 'open').mockReturnValue(null)
    await app()
    await openPage()
    goTo('about')
    fireEvent.click(document.querySelector('[data-settings-about="help"]')!)
    expect(open).toHaveBeenCalledWith('https://hew3d.com/learn/', '_blank', 'noopener')
    expect(page()).toBeInTheDocument()
    open.mockRestore()
  })
})

describe('the browser’s Back button (D28, web)', () => {
  const pop = () => new Promise<void>((r) => window.addEventListener('popstate', () => r(), { once: true }))

  it('closes Settings, and Forward afterward does nothing', async () => {
    await app()
    const push = vi.spyOn(history, 'pushState')
    await openPage()
    expect(push).toHaveBeenCalledTimes(1)
    goTo('shortcuts')
    fireEvent.click(document.querySelector('[data-settings-category="draw"]')!)
    expect(push).toHaveBeenCalledTimes(1)
    await act(async () => {
      const done = pop()
      history.back()
      await done
    })
    expect(page()).toBeNull()
    await act(async () => {
      const done = pop()
      history.forward()
      await done
    })
    expect(page()).toBeNull()
    push.mockRestore()
  })

  it('steps history back when Settings closes another way', async () => {
    await app()
    const step = vi.spyOn(history, 'back')
    await openPage()
    back()
    expect(step).toHaveBeenCalledTimes(1)
    step.mockRestore()
  })

  it('leaves a dialog above Settings in place', async () => {
    await app()
    await openPage()
    const sheet = document.createElement('div')
    sheet.setAttribute('role', 'dialog')
    sheet.setAttribute('aria-modal', 'true')
    sheet.setAttribute('data-test-sheet', '')
    document.body.appendChild(sheet)
    act(() => void window.dispatchEvent(new PopStateEvent('popstate')))
    expect(page()).toBeNull()
    expect(sheet).toBeInTheDocument()
  })

  it('adds no history entry on the desktop', async () => {
    seam.tauri = true
    await app()
    const push = vi.spyOn(history, 'pushState')
    await openPage()
    expect(push).not.toHaveBeenCalled()
    push.mockRestore()
  })
})

describe('under the page', () => {
  it('shows a setting changed elsewhere at once (a live change)', async () => {
    await app()
    await openPage()
    goTo('general')
    expect(getShowWelcome()).toBe(false)
    const el = document.getElementById('settings-show-welcome')!
    expect(el).toHaveAttribute('aria-checked', 'false')
    act(() => setShowWelcome(true))
    expect(el).toHaveAttribute('aria-checked', 'true')
    act(() => setShowWelcome(false))
  })
})

describe('a toast’s button over the page (D31)', () => {
  it('Open Model Health closes Settings, then opens the window', async () => {
    await app()
    await openPage()
    act(() => seam.viewport!.onToast('Needs a solid.', 'BlendNeedsSolid'))
    fireEvent.click(await screen.findByRole('button', { name: 'Open Model Health' }))
    expect(page()).toBeNull()
    expect(await screen.findByTestId('model-health-stub')).toBeInTheDocument()
  })

  it('a linked-copy notice’s Undo closes Settings', async () => {
    await app()
    await openPage()
    act(() => seam.viewport!.onLinkedPaint({ copies: 3, alone: null }))
    const toast = await screen.findByTestId('toast')
    fireEvent.click(within(toast).getByRole('button', { name: 'Undo' }))
    expect(page()).toBeNull()
    expect(seam.api.runUndo).toHaveBeenCalledTimes(1)
  })

  it.each([
    ['Unlock', 'unlock'],
    ['Make Unique', 'make-unique'],
  ])('a lock toast’s %s closes Settings', async (name, action) => {
    Object.assign(mockScene, { is_linked: () => false, set_locked: vi.fn(), set_nodes_locked: vi.fn() })
    await app()
    seam.lockSteps = [{ action, node: { kind: 'instance', id: 1n } }]
    await openPage()
    act(() => seam.viewport!.onToast('This is locked.', 'NodeLocked'))
    fireEvent.click(await screen.findByRole('button', { name }))
    expect(page()).toBeNull()
  })

  it('stays open when a plugin command holds the document and the button does nothing', async () => {
    await app()
    seam.lockSteps = [{ action: 'unlock', node: { kind: 'instance', id: 1n } }]
    await openPage()
    act(() => seam.viewport!.onToast('This is locked.', 'NodeLocked'))
    hold()
    fireEvent.click(await screen.findByRole('button', { name: 'Unlock' }))
    expect(page()).toBeInTheDocument()
  })
})

describe('a drag that leaves the page', () => {
  it('leaves no drop cue behind', async () => {
    await app()
    const el = await openPage()
    fireEvent.dragOver(el, { dataTransfer: { types: ['Files'], files: [], items: [] } })
    fireEvent.dragLeave(el, { dataTransfer: { types: ['Files'], files: [], items: [] } })
    back()
    hold()
    expect(document.querySelector('[data-drop-cue]')).toBeNull()
  })

  it('keeps the cue while it moves about inside the page', async () => {
    await app()
    const el = await openPage()
    fireEvent.dragOver(el, { dataTransfer: { types: ['Files'], files: [], items: [] } })
    const leave = createEvent.dragLeave(el, { dataTransfer: { types: ['Files'], files: [], items: [] } })
    Object.defineProperty(leave, 'relatedTarget', { value: el.querySelector('button') })
    fireEvent(el, leave)
    hold()
    expect(document.querySelector('[data-drop-cue]')).not.toBeNull()
  })
})

describe('a dropped file that is refused leaves Settings open (D31)', () => {
  it.each([
    ['a picture', () => picture()],
    ['a model', () => file('part.stl')],
  ])('%s while a component is open, on the web', async (_n, make) => {
    await app()
    openComponent()
    const el = await openPage()
    dropOn(el, [make()])
    expect(await screen.findByTestId('toast')).toHaveTextContent(COMPONENT_OPEN)
    expect(page()).toBeInTheDocument()
  })

  it('a picture Hew cannot read, on the web', async () => {
    await app()
    const el = await openPage()
    dropOn(el, [file('broken.png')])
    await screen.findByTestId('toast')
    expect(page()).toBeInTheDocument()
    expect(seam.api.armImagePlacement).not.toHaveBeenCalled()
  })

  it('a picture that can be placed closes it', async () => {
    await app()
    const el = await openPage()
    dropOn(el, [picture()])
    await waitFor(() => expect(seam.api.armImagePlacement).toHaveBeenCalledTimes(1))
    expect(page()).toBeNull()
  })

  async function shellDrop(paths: string[], bytes: Uint8Array) {
    await waitFor(() => expect(seam.drop).not.toBeNull())
    const answer = seam.invoke.getMockImplementation()!
    seam.invoke.mockImplementation(async (cmd, args) => (cmd === 'read_file' ? bytes.slice().buffer : answer(cmd, args)))
    act(() => seam.drop!({ payload: { type: 'drop', paths, position: { x: 5, y: 5 } } }))
    return () => void seam.invoke.mockImplementation(answer)
  }

  it.each(['/x/plan.png', '/x/part.stl'])('%s while a component is open, on the desktop', async (path) => {
    seam.tauri = true
    await app()
    openComponent()
    await openPage()
    const restore = await shellDrop([path], new Uint8Array(await picture().arrayBuffer()))
    expect(await screen.findByTestId('toast')).toHaveTextContent(COMPONENT_OPEN)
    expect(page()).toBeInTheDocument()
    restore()
  })

  it('a picture that can be placed closes it on the desktop', async () => {
    seam.tauri = true
    await app()
    await openPage()
    const restore = await shellDrop(['/x/plan.png'], new Uint8Array(await picture().arrayBuffer()))
    await waitFor(() => expect(seam.api.armImagePlacement).toHaveBeenCalledTimes(1))
    expect(page()).toBeNull()
    restore()
  })
})

describe('a file opened from the operating system during a hold (D31)', () => {
  it('leaves Settings open until the document is free, then closes it and opens', async () => {
    seam.tauri = true
    await app()
    await waitFor(() => expect(seam.listeners.has('menu-open-path')).toBe(true))
    await openPage()
    hold()
    act(() => void seam.listeners.get('menu-open-path')!({ payload: '/x/model.hew' }))
    await settle()
    expect(page()).toBeInTheDocument()
    act(() => setBusy(null))
    await waitFor(() => expect(page()).toBeNull())
  })
})

describe('the covered window takes no focus (D19, D30)', () => {
  const reachable = (el: Element) => el.closest('[inert]') === null

  it('is inert while Settings is open, and works again after', async () => {
    await app()
    const rail = screen.getByTitle('Rectangle (R)')
    const menu = screen.getByTestId('menu-bar')
    const status = document.querySelector('[data-testid="viewport-stub"]')!
    for (const el of [rail, menu, status]) expect(reachable(el)).toBe(true)
    const el = await openPage()
    for (const covered of [rail, menu, status]) expect(reachable(covered)).toBe(false)
    expect(reachable(el)).toBe(true)
    expect(el.contains(document.activeElement)).toBe(true)
    // Nothing that takes focus is left outside the page.
    const left = [...document.querySelectorAll('button, input, select, textarea, a[href], [tabindex="0"]')]
      .filter((x) => !el.contains(x) && reachable(x))
    expect(left).toEqual([])
    back()
    expect(document.querySelector('[inert]:not(.fillet-profile-expansion):not(.tool-options-content)')).toBeNull()
  })

  it('leaves toasts and the busy notice in reach', async () => {
    await app()
    await openPage()
    act(() => seam.viewport!.onToast('Needs a solid.', 'BlendNeedsSolid'))
    hold()
    expect(reachable(await screen.findByRole('button', { name: 'Open Model Health' }))).toBe(true)
    expect(reachable(within(screen.getByTestId('busy-notice')).getByRole('button', { name: 'Cancel' }))).toBe(true)
  })

  it('leaves the palette, the Save prompt and the panic banner in reach', async () => {
    seam.tauri = true
    await app()
    await waitFor(() => expect(seam.close).not.toBeNull())
    dirty()
    await openPage()
    press('k', { code: 'KeyK', ctrlKey: true })
    expect(reachable(screen.getByPlaceholderText(/search tools, actions, help/i))).toBe(true)
    act(() => void seam.close!({ preventDefault() {} }))
    await waitFor(() => expect(unsavedPrompt()).toBeInTheDocument())
    expect(reachable(unsavedPrompt()!)).toBe(true)
    act(() => seam.viewport!.onToast('RuntimeError: unreachable'))
    expect(reachable(await screen.findByRole('button', { name: 'Reload' }))).toBe(true)
  })
})
