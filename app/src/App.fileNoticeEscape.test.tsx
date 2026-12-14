/**
 *  — App orchestration tests.
 *
 * Covers:
 *   - Loading state shown before kernel resolves
 *   - Full UI appears after kernel loads
 *   - Tool switching via tool-rail button clicks
 *   - Keyboard shortcuts: Space→Select, bare R→Rectangle (SketchUp-for-Windows
 *     scheme,  — this test file runs under jsdom, which resolves as
 *     non-Mac), Ctrl+Shift+I→toggle Model Info
 *   - Docked tray section collapse/expand state ( — replaced the old
 *     floating, draggable panels; FloatingPanel.tsx deleted)
 *   - Object Info renders no boilerplate when nothing is selected
 *
 * Stubs only:
 *   - src/wasm/loader  (loadKernel — calls a .wasm file that doesn't exist in CI)
 *   - src/viewport/Viewport  (three.js / WebGL do not work in jsdom)
 *
 * All other imports (io, log, settings, recording, etc.) run their real code
 * against the in-memory Storage polyfill provided by src/test/setup.ts.
 */

import { resetHealthReportCache } from './health/healthReport'
import { BANNED_RE, readableText } from './health/bannedWords'
import { StrictMode } from 'react'
import { render, screen, fireEvent, waitFor, within, act, cleanup } from '@testing-library/react'
import { describe, expect, it, vi, beforeAll, afterAll, beforeEach, afterEach, onTestFinished } from 'vitest'
import { requiresPreview } from './test/requiresPreview'

/**
 * Scope a query to the top menu bar. Tool/panel names (e.g. "Select",
 * "Model Info") also appear in the status bar and docked-tray section
 * headers, so a bare screen.getByText is ambiguous in the full App; the
 * checkmark state we care about lives only inside the open dropdown, which
 * is within the menu bar.
 */
const menubar = () => within(screen.getByTestId('menu-bar'))

// ---------------------------------------------------------------------------
// Mocks — vi.mock() is hoisted before imports, so these must appear first.
// ---------------------------------------------------------------------------

// A minimal mock Scene sufficient for App to start and render its full UI.
// Shared across all tests in this file; vi.clearAllMocks() resets call counts.
const mockScene = {
  // Events (docs/agents/HEW_API.md §4.5): the units mirror and the
  // document lifecycle notes.
  set_display_units: vi.fn(),
  // Selection and view state (docs/agents/HEW_API.md §7): the mirrors the
  // bus reads.
  set_ui_selection: vi.fn(),
  set_ui_isolation: vi.fn(),
  set_ui_context: vi.fn(),
  set_ui_gesture_armed: vi.fn(),
  note_tool_changed: vi.fn(),
  note_document_event: vi.fn(),
  document_id: vi.fn(() => undefined),
  ensure_document_id: vi.fn(() => '00000000-0000-4000-8000-000000000000'),
  busy: () => false,
  // The history generation a live `expect_generation` is compared with.
  history_generation: vi.fn(() => 5n),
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
  has_smoothed_objects: () => false,
  smoothed_object_ids: () => new BigUint64Array(0),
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
  node_parent: (_kind: number, _id: bigint) => undefined as bigint | undefined,
  is_linked: (_id: bigint) => false,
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
  instance_expanded_inherited: () => new BigUint64Array(),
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

// wasm/kernelMemory — the real module reads the memory loader.ts hands it,
// which the mocked loader never does; null (not loaded) is the default here
// and the out-of-memory open test sets a figure at the wasm32 ceiling.
vi.mock('./wasm/kernelMemory', () => ({
  kernelMemoryBytes: vi.fn((): number | null => null),
  setKernelMemory: vi.fn(),
}))

// Viewport — renders nothing; viewportApi.current stays null (App guards
// all viewportApi calls with optional chaining).
vi.mock('./viewport/Viewport', () => ({
  default: vi.fn(() => null),
}))

// io/fileHost — only makeFileHost is mocked (as a spy defaulting to the real
// implementation) so the "import seeds hidden state" test can substitute a
// FileHost stub whose openForImport() resolves without a real file dialog.
// Every other test never triggers Open/Import, so the real WebFileHost is
// harmless there.
// `isTauri` reads through a switch so the Revert block can exercise the
// desktop side effects (read_file, push_recent); it is off everywhere else.
const tauriMode = vi.hoisted(() => ({ on: false }))
vi.mock('./io/fileHost', async (importOriginal) => {
  const actual = await importOriginal<typeof import('./io/fileHost')>()
  return {
    ...actual,
    makeFileHost: vi.fn(actual.makeFileHost),
    // The native-menu sync block below also flips the desktop flags on for one test.
    get isTauri() {
      return tauriMode.on || nativeMenu.on || actual.isTauri
    },
  }
})

// The Tauri core bridge: only the Revert block's desktop path calls it.
const tauriCore = vi.hoisted(() => ({
  invoke: vi.fn(async (_cmd: string, _args?: unknown): Promise<unknown> => undefined),
}))

// The live bridge is a no-op outside Tauri; the spy keeps the operation
// runner App hands it, so a test can drive a live `revert` the way the shell does.
const liveBridge = vi.hoisted(() => ({
  runOp: null as null | ((op: string, args: Record<string, unknown>) => Promise<{ ok: boolean; refusal?: string; message?: string }>),
  deps: null as unknown,
}))
vi.mock('./api/liveBridge', async (importOriginal) => {
  const actual = await importOriginal<typeof import('./api/liveBridge')>()
  return {
    ...actual,
    installLiveBridge: vi.fn((deps: { runOp?: typeof liveBridge.runOp }) => {
      liveBridge.runOp = deps.runOp ?? null
      liveBridge.deps = deps
      return () => {}
    }),
  }
})

// platform + the Tauri bridge — only the native-menu sync test turns these on
// (the effect that pushes check marks to the macOS menu bar needs isTauri &&
// isMac and an `invoke` to observe).
const nativeMenu = vi.hoisted(() => ({
  on: false,
  invoke: vi.fn(async (..._args: unknown[]) => undefined),
  menuAction: null as ((event: { payload: string }) => void) | null,
}))
vi.mock('./platform', async (importOriginal) => {
  const actual = await importOriginal<typeof import('./platform')>()
  return { ...actual, get isMac() { return nativeMenu.on || actual.isMac } }
})
vi.mock('@tauri-apps/api/core', async (importOriginal) => {
  const actual = await importOriginal<typeof import('@tauri-apps/api/core')>()
  // One mock for both blocks: the native-menu block observes `invoke` while it
  // is on; everywhere else the Revert block's spy answers.
  return {
    ...actual,
    invoke: (cmd: string, args?: unknown) =>
      nativeMenu.on ? nativeMenu.invoke(cmd, args) : tauriCore.invoke(cmd, args),
  }
})
vi.mock('@tauri-apps/api/event', async (importOriginal) => {
  const actual = await importOriginal<typeof import('@tauri-apps/api/event')>()
  return { ...actual, listen: async () => () => {} }
})
vi.mock('@tauri-apps/api/webviewWindow', () => ({
  getCurrentWebviewWindow: () => ({
    listen: async (event: string, cb: (e: { payload: string }) => void) => {
      if (event === 'menu-action') nativeMenu.menuAction = cb
      return () => {}
    },
  }),
}))

// library/itemFiles — passthrough, except that a test can queue a gate to
// hold one `withoutRemoteNoteIfAny` call: the step a Save waits on between
// serializing the document and writing it.
const noteStripGates = vi.hoisted(() => [] as Promise<void>[])
// The same passthrough can answer an item's summary, which otherwise needs
// the real kernel module (Save to Library reads it before its stamp).
const itemSummary = vi.hoisted(() => ({ value: null as null | Record<string, unknown> }))
vi.mock('./library/itemFiles', async (importOriginal) => {
  const actual = await importOriginal<typeof import('./library/itemFiles')>()
  return {
    ...actual,
    readItemSummary: async (bytes: Uint8Array) =>
      (itemSummary.value as Awaited<ReturnType<typeof actual.readItemSummary>> | null) ?? actual.readItemSummary(bytes),
    withoutRemoteNoteIfAny: async (bytes: Uint8Array) => {
      const gate = noteStripGates.shift()
      if (gate !== undefined) await gate
      return actual.withoutRemoteNoteIfAny(bytes)
    },
  }
})

// io/libraryStore — passthrough, except that a test can stand in a Library
// that is available (jsdom has no storage for the real one).
const libraryStandIn = vi.hoisted(() => ({ store: null as null | Record<string, unknown> }))
vi.mock('./io/libraryStore', async (importOriginal) => {
  const actual = await importOriginal<typeof import('./io/libraryStore')>()
  return {
    ...actual,
    libraryStore: () => (libraryStandIn.store as ReturnType<typeof actual.libraryStore> | null) ?? actual.libraryStore(),
  }
})

// io/savePanel — the desktop's native save panel. Off by default (every
// other test here runs the browser path); the native-panel block below
// switches it on and answers for the panel.
vi.mock('./io/savePanel', async (importOriginal) => {
  const actual = await importOriginal<typeof import('./io/savePanel')>()
  return { ...actual, hasNativeSavePanel: vi.fn(() => false), pickSaveTarget: vi.fn() }
})

// io/recoveryStore — only makeRecoveryStore is mocked (jsdom has no
// IndexedDB, so the real WebRecoveryStore silently no-ops and could never
// report a snapshot). Tests seed `recoveryState.listings` to simulate a
// crash snapshot awaiting recovery; shouldPromptRecovery stays real.
//
// `write`/`clear` are `vi.fn()`s (not bare closures) so the autosave
// arm/disarm describe block below can observe call counts and override
// resolve/reject behavior per test (a write failure must re-arm the tick).
// Every OTHER describe block only cares that these no-op successfully,
// which `vi.clearAllMocks()` (already called in most `beforeEach`s here)
// preserves — it clears call history, not the resolved-value implementation
// installed once at hoist time.
const recoveryState = vi.hoisted(() => ({
  listings: [] as { slot: string; meta: { version: 1; savedAt: number; name: string; path: string | null } }[],
  write: vi.fn(async (_bytes: Uint8Array, _meta: unknown, _options?: unknown) => {}),
  clear: vi.fn(async () => {}),
  writeSource: vi.fn(async (_source: Uint8Array | null) => {}),
  claim: vi.fn(async (_slot: string): Promise<unknown> => null),
  adopt: vi.fn(async (_slot: string) => {}),
  made: 0,
}))
vi.mock('./io/recoveryStore', async (importOriginal) => {
  const actual = await importOriginal<typeof import('./io/recoveryStore')>()
  return {
    ...actual,
    makeRecoveryStore: () => ({
      made: ++recoveryState.made,
      write: recoveryState.write,
      list: async () => recoveryState.listings,
      claim: recoveryState.claim,
      adopt: recoveryState.adopt,
      clear: recoveryState.clear,
      discardAll: async () => {},
      writeSource: recoveryState.writeSource,
    }),
  }
})

// io/recents — jsdom has no IndexedDB, so the real implementation already
// silently no-ops there; mocked explicitly (matching io/recoveryStore's
// precedent just above) so tests can assert App.tsx calls it at the right
// seam without depending on a real IndexedDB round trip (io/recents.test.ts
// covers that).
vi.mock('./io/recents', () => ({
  listRecents: vi.fn(async () => []),
  recordRecent: vi.fn(async () => undefined),
}))

// The plugin host's loader root, and the walls in front of it. Off by
// default (every other test here sees the app's own); the plugin menus block
// at the end stands in a host that hands the window a real contributions
// store. `behaviorEnabled` is asked when the app takes the contributions, not
// once at import.
const pluginSeam = vi.hoisted(() => ({
  load: null as null | (() => Promise<(opts: unknown) => () => void>),
  gateOff: false,
}))
vi.mock('./preview/loaderRoots', async (importOriginal) => {
  const actual = await importOriginal<typeof import('./preview/loaderRoots')>()
  return {
    ...actual,
    get loadPluginHost() {
      return pluginSeam.load ?? actual.loadPluginHost
    },
  }
})
vi.mock('./preview', async (importOriginal) => {
  const actual = await importOriginal<typeof import('./preview')>()
  return {
    ...actual,
    loaderEnabled: (id: string) => (pluginSeam.load !== null && id === 'plugins') || actual.loaderEnabled(id),
    behaviorEnabled: (id: string) =>
      id === 'plugin-contributions' && pluginSeam.load !== null ? !pluginSeam.gateOff : actual.behaviorEnabled(id),
  }
})

import App from './App'
import Viewport from './viewport/Viewport'
import { recordRecent } from './io/recents'
import { getTrayLayout, setTrayLayout, DEFAULT_TRAY_LAYOUT } from './settings/trayLayout'
import { setShowWelcome } from './settings/welcomeScreen'
import * as LogStore from './log/LogStore'
import { resetStlImportUnitForTest } from './settings/stlImportUnit'
import { makeFileHost, type DocFormat, type FileHost, type FileRef } from './io/fileHost'
import * as savePanel from './io/savePanel'
import { isPristineDocument, sameSessionStackIdentity, AUTOSAVE_INTERVAL_MS } from './App'
import type { DocSessionState } from './io/documentSession'
import type { Scene } from './wasm/loader'
import { MATERIAL_SENTINEL } from './tools/PaintTool'
import { clearOpenAttempt, getFailedOpen } from './log/failedOpen'
import { clearKernelStop, getKernelStop, getPanicCapture, KERNEL_PANIC_EVENT } from './log/panicCapture'
import { kernelMemoryBytes } from './wasm/kernelMemory'
import { resetAllChords, setChords } from './keymap/keymap'
import { createContributionStore, type ContributionStore } from './plugins/contributionStore'
import { createPluginUi } from './plugins/pluginUi'
import { hostToast } from './plugins/pluginToast'
import { createWindowStore } from './plugins/windowStore'
import { clearRecent } from './palette/recency'

// ---------------------------------------------------------------------------
// Helpers
// ---------------------------------------------------------------------------

// Tray-section state persists across renders now ( trayLayout
// singleton), so tests that collapse a section would otherwise leak that
// state into every later render of <App />. Reset before each test —
// individual tests then seed their own layout where needed.
beforeEach(() => {
  setTrayLayout(DEFAULT_TRAY_LAYOUT)
  // A bare launch would (correctly) open the welcome screen over the app;
  // these tests exercise other surfaces, so opt out. The welcome screen's
  // own launch test re-enables it explicitly.
  setShowWelcome(false)
  // No crash snapshot unless a test seeds one.
  recoveryState.listings = []
  // Reset call history AND any per-test resolve/reject override (the
  // autosave arm/disarm describe block installs `mockRejectedValueOnce` —
  // reset back to a clean always-succeeds no-op so no override leaks into
  // an unrelated later test).
  recoveryState.write.mockReset().mockResolvedValue(undefined)
  recoveryState.clear.mockReset().mockResolvedValue(undefined)
  recoveryState.claim.mockReset().mockResolvedValue(null)
  recoveryState.adopt.mockReset().mockResolvedValue(undefined)
})

/**
 * Render <App /> and wait until the kernel has loaded (i.e. the tool rail
 * becomes visible). Returns when the "Rectangle (R)" row is in DOM.
 */
async function renderAndLoad() {
  render(<App />)
  // The loading state says "Loading kernel…". Wait for it to clear.
  await waitFor(() => screen.getByTitle('Rectangle (R)'), { timeout: 2000 })
}

// ---------------------------------------------------------------------------
// Tests
// ---------------------------------------------------------------------------


// ---------------------------------------------------------------------------
// One Escape clears all file-notice bars (S14), through the real App.
// ---------------------------------------------------------------------------
import userEvent from '@testing-library/user-event'
import { flushSync } from 'react-dom'

describe('App — one Escape clears every file-notice bar', () => {
  const defaultLoad = mockScene.load
  let fakeFileHost: FileHost
  const scene = mockScene as Record<string, unknown>

  beforeEach(() => {
    vi.clearAllMocks()
    setTrayLayout(DEFAULT_TRAY_LAYOUT)
    fakeFileHost = {
      open: vi.fn(),
      save: vi.fn(),
      saveAs: vi.fn(),
      openForImport: vi.fn(),
      openAny: vi.fn(),
      exportBinary: vi.fn(),
    }
    vi.mocked(makeFileHost).mockReturnValue(fakeFileHost)
  })
  afterEach(() => {
    mockScene.load = defaultLoad
    vi.mocked(makeFileHost).mockReset()
    delete scene.load_notes_json
    delete scene.newer_data_json
  })

  const triggerOpen = () => {
    fireEvent.click(screen.getByRole('button', { name: /^file$/i }))
    fireEvent.mouseDown(menubar().getByText('Open…'))
  }
  const openFile = async (name: string) => {
    vi.mocked(fakeFileHost.openAny).mockResolvedValue({ kind: 'hew', name, bytes: new Uint8Array([1]), handle: null })
    triggerOpen()
    await waitFor(() => expect(screen.getByText(name)).toBeInTheDocument())
  }
  const setNotes = (g: number, d: number) => {
    scene.load_notes_json = () => JSON.stringify({ groups_untangled: g, items_in_two_groups: d })
  }
  const setNewer = () => {
    scene.newer_data_json = () =>
      JSON.stringify({
        features: [{ name: 'future-a', since: '9.8.0', rule: 'keep', approx: false, owners: 1 }],
        leftovers: [],
        touched: 0,
        readonlyOwners: 0,
      })
  }
  const newerUp = () => screen.queryByTestId('newer-data-bar') !== null
  const openUp = () => screen.queryByTestId('open-notice-bar') !== null
  const escape = () => userEvent.keyboard('{Escape}')
  const watchEscape = () => {
    const seen: boolean[] = []
    const fn = (e: KeyboardEvent) => {
      if (e.key === 'Escape') seen.push(e.defaultPrevented)
    }
    window.addEventListener('keydown', fn)
    onTestFinished(() => window.removeEventListener('keydown', fn))
    return seen
  }

  it('open notice alone: one Escape clears it', async () => {
    setNotes(1, 0)
    await renderAndLoad()
    await openFile('cycle.hew')
    expect(await screen.findByTestId('open-notice-bar')).toBeInTheDocument()
    await escape()
    expect(openUp()).toBe(false)
  })

  it('newer-data bar alone: one Escape clears it', async () => {
    setNewer()
    await renderAndLoad()
    await openFile('newer.hew')
    expect(await screen.findByTestId('newer-data-bar')).toBeInTheDocument()
    await escape()
    expect(newerUp()).toBe(false)
  })

  it('both bars (newer data + cycle): ONE Escape clears both', async () => {
    setNotes(1, 0)
    setNewer()
    await renderAndLoad()
    await openFile('both-bars.hew')
    await screen.findByTestId('newer-data-bar')
    await screen.findByTestId('open-notice-bar')
    await escape()
    expect(openUp()).toBe(false)
    expect(newerUp()).toBe(false)
  })

  it('cycle + double membership + newer data: ONE Escape clears everything', async () => {
    setNotes(1, 2)
    setNewer()
    await renderAndLoad()
    await openFile('all-three.hew')
    await screen.findByTestId('newer-data-bar')
    expect(await screen.findByTestId('open-notice-untangled')).toBeInTheDocument()
    expect(screen.getByTestId('open-notice-two-groups')).toBeInTheDocument()
    await escape()
    expect(openUp()).toBe(false)
    expect(newerUp()).toBe(false)
  })

  it('both bars survive an App re-render, then one Escape clears both', async () => {
    setNotes(1, 0)
    setNewer()
    await renderAndLoad()
    await openFile('both-bars.hew')
    await screen.findByTestId('open-notice-bar')
    const calls = vi.mocked(Viewport).mock.calls
    act(() => (calls[calls.length - 1][0] as unknown as { onDocumentChanged: () => void }).onDocumentChanged())
    expect(newerUp() && openUp()).toBe(true)
    await escape()
    expect(openUp()).toBe(false)
    expect(newerUp()).toBe(false)
  })

  it('after the bars clear, a second Escape behaves exactly as it does with no bars ever shown', async () => {
    const seen = watchEscape()
    await renderAndLoad()
    await escape()
    const baseline = seen.slice()
    expect(baseline).toHaveLength(1)
    seen.length = 0
    setNotes(1, 2)
    setNewer()
    await openFile('both-bars.hew')
    await screen.findByTestId('open-notice-bar')
    await escape()
    expect(openUp() || newerUp()).toBe(false)
    seen.length = 0
    await escape()
    expect(seen).toEqual(baseline)
  })

  it('a bar from a later open still responds to Escape after an earlier open cleared', async () => {
    setNotes(1, 0)
    setNewer()
    await renderAndLoad()
    await openFile('first.hew')
    await screen.findByTestId('open-notice-bar')
    await escape()
    expect(openUp() || newerUp()).toBe(false)
    await openFile('second.hew')
    await screen.findByTestId('open-notice-bar')
    await screen.findByTestId('newer-data-bar')
    await escape()
    expect(openUp() || newerUp()).toBe(false)
  })

  // A browser runs a microtask checkpoint after each listener of a real key
  // event; jsdom's dispatchEvent and act() do not, which hides listener-order
  // bugs. Wrap document keydown listeners to flushSync after they run, and
  // dispatch outside act().
  describe('with a browser-style flush between keydown listeners', () => {
    const realAdd = document.addEventListener
    const realRemove = document.removeEventListener
    const wrapped = new Map<EventListenerOrEventListenerObject, EventListener>()
    const g = globalThis as { IS_REACT_ACT_ENVIRONMENT?: boolean }
    beforeEach(() => {
      document.addEventListener = ((type: string, fn: EventListenerOrEventListenerObject, opts?: unknown) => {
        if (type !== 'keydown' || typeof fn !== 'function') return realAdd.call(document, type, fn, opts as boolean)
        const w: EventListener = (e) => {
          fn(e)
          flushSync(() => {})
        }
        wrapped.set(fn, w)
        return realAdd.call(document, type, w, opts as boolean)
      }) as typeof document.addEventListener
      document.removeEventListener = ((type: string, fn: EventListenerOrEventListenerObject, opts?: unknown) =>
        realRemove.call(document, type, wrapped.get(fn) ?? fn, opts as boolean)) as typeof document.removeEventListener
    })
    afterEach(() => {
      document.addEventListener = realAdd
      document.removeEventListener = realRemove
      wrapped.clear()
    })
    const rawEscape = () => {
      const prev = g.IS_REACT_ACT_ENVIRONMENT
      g.IS_REACT_ACT_ENVIRONMENT = false
      try {
        document.dispatchEvent(new KeyboardEvent('keydown', { key: 'Escape', bubbles: true, cancelable: true }))
      } finally {
        g.IS_REACT_ACT_ENVIRONMENT = prev
      }
    }

    it('both bars (newer data + cycle): ONE Escape clears both', async () => {
      setNotes(1, 0)
      setNewer()
      await renderAndLoad()
      await openFile('both-bars.hew')
      await screen.findByTestId('newer-data-bar')
      await screen.findByTestId('open-notice-bar')
      rawEscape()
      expect(openUp()).toBe(false)
      expect(newerUp()).toBe(false)
    })

    it('cycle + double membership + newer data: ONE Escape clears everything', async () => {
      setNotes(1, 2)
      setNewer()
      await renderAndLoad()
      await openFile('all-three.hew')
      await screen.findByTestId('newer-data-bar')
      await screen.findByTestId('open-notice-bar')
      rawEscape()
      expect(openUp()).toBe(false)
      expect(newerUp()).toBe(false)
    })
  })
})
