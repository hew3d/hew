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
  // The import-as-the-document call is served by the per-format mocks below, so each test's own mock still sees its call.
  import_as_document: (kind: string, bytes: Uint8Array, images: unknown, unitScale: number, name?: string) => {
    const m = mockScene as unknown as Record<string, (...a: unknown[]) => unknown>
    return kind === 'stl' ? m.import_stl(bytes, unitScale, name) : kind === 'dae' ? m.import_dae(bytes, images) : kind === 'gltf' ? m.import_gltf(bytes) : m.import_skp(bytes)
  },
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

// The site handoff: the protocol itself is covered by io/siteHandoff.test.ts.
// Here the module is a switch (is a handoff tab) and a spy (the file it hands
// over), so App's wiring is what is under test.
const handoff = vi.hoisted(() => ({
  requested: false,
  strip: vi.fn(),
  receive: vi.fn(async (): Promise<unknown> => null),
}))
vi.mock('./io/siteHandoff', async (importOriginal) => {
  const actual = await importOriginal<typeof import('./io/siteHandoff')>()
  return {
    ...actual,
    siteHandoffRequested: () => handoff.requested,
    stripSiteHandoffParam: () => handoff.strip(),
    receiveSiteHandoffFile: () => handoff.receive(),
  }
})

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

// library/ghostBuilder — passthrough, except that a test can make the ghost
// build throw a kernel refusal (the Library insert / paste preview paths).
const ghostFailure = vi.hoisted(() => ({ message: '' }))
vi.mock('./library/ghostBuilder', async (importOriginal) => {
  const actual = await importOriginal<typeof import('./library/ghostBuilder')>()
  return {
    ...actual,
    buildItemGhost: vi.fn(async (bytes: Uint8Array) => {
      if (ghostFailure.message !== '') throw new Error(ghostFailure.message)
      return actual.buildItemGhost(bytes)
    }),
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
  listings: [] as { slot: string; meta: { version: 1; savedAt: number; name: string; path: string | null; format?: string } }[],
  write: vi.fn(async (_bytes: Uint8Array, _meta: unknown, _options?: unknown) => {}),
  clear: vi.fn(async () => {}),
  writeSource: vi.fn(async (_source: Uint8Array | null) => {}),
  claim: vi.fn(async (_slot: string): Promise<unknown> => null),
  adopt: vi.fn(async (_slot: string) => {}),
  made: 0,
  // When set, list() resolves only after this promise does (a slow store).
  listGate: null as Promise<void> | null,
}))
vi.mock('./io/recoveryStore', async (importOriginal) => {
  const actual = await importOriginal<typeof import('./io/recoveryStore')>()
  return {
    ...actual,
    makeRecoveryStore: () => ({
      made: ++recoveryState.made,
      write: recoveryState.write,
      list: async () => {
        if (recoveryState.listGate !== null) await recoveryState.listGate
        return recoveryState.listings
      },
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
  /** A stand-in for the Library's Plugins side (see the last block). */
  side: null as unknown,
}))
vi.mock('./preview/loaderRoots', async (importOriginal) => {
  const actual = await importOriginal<typeof import('./preview/loaderRoots')>()
  return {
    ...actual,
    get loadPluginHost() {
      return pluginSeam.load ?? actual.loadPluginHost
    },
    get pluginsSide() {
      return pluginSeam.side ?? (actual as { pluginsSide?: unknown }).pluginsSide ?? null
    },
  }
})
vi.mock('./preview', async (importOriginal) => {
  const actual = await importOriginal<typeof import('./preview')>()
  return {
    ...actual,
    loaderEnabled: (id: string) => (pluginSeam.load !== null && id === 'plugins') || actual.loaderEnabled(id),
    actionAllowed: (id: string) => (pluginSeam.load !== null && id === 'open-plugins') || actual.actionAllowed(id),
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
import * as THREE from 'three'
import { LineTool } from './tools/LineTool'
import { draftMock } from './tools/draftMock'
import { DragCommitGate } from './viewport/dragCommit'
import type { Snap } from './tools/types'
import type { Ray } from './viewport/math'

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
  // The loading state says "Loading kernel…". Wait for it to clear. The first
  // render of the whole app is CPU work, so it gets the suite's default wait.
  await waitFor(() => screen.getByTitle('Rectangle (R)'))
}

// ---------------------------------------------------------------------------
// Tests
// ---------------------------------------------------------------------------

describe('App — the bus view mirrors', () => {
  it('selection effect mirrors into the scene', async () => {
    vi.clearAllMocks()
    await renderAndLoad()
    // Mount mirrors the empty selection and the active tool. The mirror
    // effects run after the rail first paints, so wait for them.
    await waitFor(() => {
      expect(mockScene.set_ui_selection).toHaveBeenLastCalledWith('[]')
      expect(mockScene.note_tool_changed).toHaveBeenLastCalledWith('Select')
    })
    const props = (): {
      onSelectMany: (nodes: { kind: string; id: bigint }[], mode: string) => void
    } => {
      const calls = vi.mocked(Viewport).mock.calls
      return calls[calls.length - 1][0] as never
    }
    act(() => {
      props().onSelectMany(
        [
          { kind: 'object', id: 4n },
          { kind: 'instance', id: 9007199254740993n },
        ],
        'replace',
      )
    })
    await waitFor(() =>
      expect(mockScene.set_ui_selection).toHaveBeenLastCalledWith(
        '[{"kind":"object","id":"4"},{"kind":"instance","id":"9007199254740993"}]',
      ),
    )
    // Clearing the selection mirrors an empty one.
    act(() => {
      props().onSelectMany([], 'replace')
    })
    await waitFor(() => expect(mockScene.set_ui_selection).toHaveBeenLastCalledWith('[]'))
  })
})

describe('App — the page going away', () => {
  const pagehide = (persisted: boolean): void => {
    const e = new Event('pagehide') as Event & { persisted: boolean }
    Object.defineProperty(e, 'persisted', { value: persisted })
    window.dispatchEvent(e)
  }
  const closes = (): number =>
    vi.mocked(mockScene.note_document_event).mock.calls.filter(([kind]) => kind === 'closed').length

  it('closes the document on pagehide only when the page is not kept for the back/forward cache', async () => {
    await renderAndLoad()
    vi.mocked(mockScene.note_document_event).mockClear()
    pagehide(true)
    expect(closes()).toBe(0)
    pagehide(false)
    expect(closes()).toBe(1)
  })
})

describe('App — a bus hide re-reads the hidden state', () => {
  afterEach(() => {
    vi.mocked(Viewport).mockImplementation((() => null) as never)
    mockScene.user_hidden_kinds = () => new Uint8Array()
    mockScene.user_hidden_ids = () => new BigUint64Array()
  })

  it('hidden_changed with something already hidden pushes the fresh set, not the last render\'s', async () => {
    vi.clearAllMocks()
    // A viewport that remembers what it was told to hide.
    let hidden: { objects: bigint[]; instances: bigint[] } = { objects: [], instances: [] }
    const setHidden = vi.fn((objects: bigint[], instances: bigint[]) => {
      hidden = { objects: [...objects], instances: [...instances] }
    })
    const api: Record<string, unknown> = {
      setHidden,
      getHiddenIds: () => hidden,
      getEffectiveHiddenIds: () => hidden,
    }
    const proxy = new Proxy(api, {
      get: (t, k) => {
        if (typeof k === 'string' && !(k in t)) t[k] = vi.fn()
        return t[k as string]
      },
    })
    vi.mocked(Viewport).mockImplementation(((props: { apiRef?: { current: unknown } }) => {
      if (props.apiRef !== undefined) props.apiRef.current = proxy
      return null
    }) as never)
    await renderAndLoad()
    const { applyPendingViewDirectives, directiveTargets } = await import('./api/liveBridge')
    const deps = liveBridge.deps as Parameters<typeof directiveTargets>[0]
    const busHide = (ids: bigint[]) => {
      mockScene.user_hidden_kinds = () => new Uint8Array(ids.length)
      mockScene.user_hidden_ids = () => BigUint64Array.from(ids)
      // The bridge's `hidden_changed` arm: re-seed, then reconcile, in one tick.
      act(() => {
        applyPendingViewDirectives('[{"kind":"hidden_changed"}]', directiveTargets(deps))
      })
    }
    // obj 1 is hidden already (say through the Outliner), then a bus hide
    // adds obj 2: both stay hidden.
    busHide([1n])
    expect(hidden.objects).toEqual([1n])
    busHide([1n, 2n])
    expect([...hidden.objects].sort()).toEqual([1n, 2n])
    // A bus show of obj 1: only obj 2 stays hidden.
    busHide([2n])
    expect(hidden.objects).toEqual([2n])
  })
})

describe('App — loading state', () => {
  it('shows "Loading kernel…" before the kernel resolves', () => {
    // Delay the resolution so we can see the loading state.
    // We still need to let it eventually resolve or the afterEach cleanup
    // will complain about pending state updates — so just check the initial DOM.
    render(<App />)
    expect(screen.getByText(/loading kernel/i)).toBeInTheDocument()
  })
})

describe('App — loaded state', () => {
  beforeEach(() => {
    vi.clearAllMocks()
  })

  it('renders the tool rail rows after the kernel loads', async () => {
    await renderAndLoad()
    // A sampling of the rail's rows (title = tool name + shortcut). jsdom
    // resolves as non-Mac, so these use the bare-letter Windows/Linux/Web
    // scheme, not macOS's Cmd-combo one.
    expect(screen.getByTitle('Select (Spc)')).toBeInTheDocument()
    expect(screen.getByTitle('Rectangle (R)')).toBeInTheDocument()
    expect(screen.getByTitle('Arc (A)')).toBeInTheDocument()
    expect(screen.getByTitle('Push/Pull (P)')).toBeInTheDocument()
  })

  it('renders the web MenuBar (nativeMenuBar=false in jsdom)', async () => {
    await renderAndLoad()
    expect(screen.getByTestId('menu-bar')).toBeInTheDocument()
  })

  it('docked tray: Object Info and Outliner expanded by default, Materials and Tags collapsed', async () => {
    await renderAndLoad()
    expect(screen.getByRole('button', { name: /object info/i })).toHaveAttribute('aria-expanded', 'true')
    expect(screen.getByRole('button', { name: /outliner/i })).toHaveAttribute('aria-expanded', 'true')
    expect(screen.getByRole('button', { name: /^materials$/i })).toHaveAttribute('aria-expanded', 'false')
    expect(screen.getByRole('button', { name: /^tags$/i })).toHaveAttribute('aria-expanded', 'false')
  })

  it('Object Info panel shows no boilerplate when selection is empty', async () => {
    await renderAndLoad()
    // The empty-selection Object Info panel renders nothing at all now — the
    // old "Select an object." prompt was removed as boilerplate.
    expect(screen.queryByText(/select an object/i)).not.toBeInTheDocument()
  })
})

describe('App — Model Health badge reads the cheap summary', () => {
  it('shows the open count from health_summary_json and never reads the full report while the window is closed', async () => {
    const m = mockScene as unknown as Record<string, unknown>
    const defaultSummary = m.health_summary_json
    const report = vi.fn(() => '{"rows":[],"families":[],"counts":{}}')
    m.health_report_json = report
    m.health_summary_json = () =>
      JSON.stringify({
        counts: { objects: 4, solids: 2, flat_sheets: 1, bent_sheets: 0, cappable: 1, holes: 0, mixed: 0, non_manifold: 0 },
        open: [['3', 'flat_sheet', false], ['4', 'cappable', false]],
      })
    try {
      await renderAndLoad()
      const badge = await waitFor(() => {
        const el = document.querySelector('[data-health-badge]')
        if (el === null) throw new Error('no badge yet')
        return el
      })
      expect(badge).toHaveAttribute('data-health-badge', 'open')
      // Neutral, and it counts every object that isn't solid (the panel included).
      expect(badge.textContent).toBe('4 objects · 2 not solid')
      expect(badge).toHaveAttribute('title', "List the objects that aren't solid")
      expect((badge as HTMLElement).style.background).toBe('var(--surface-overlay)')
      expect(readableText(badge.parentElement as HTMLElement)).not.toMatch(BANNED_RE)
      expect(screen.queryByRole('dialog', { name: 'Model Health' })).not.toBeInTheDocument()
      expect(report).not.toHaveBeenCalled()
    } finally {
      m.health_summary_json = defaultSummary
      delete m.health_report_json
    }
  })
})

describe('App — Make Solid entry points', () => {
  const m = mockScene as unknown as Record<string, unknown>
  const OPEN_ROW = {
    object: '4', name: 'Wall', definition: null, definition_name: null, placements: 1, instances: [], accepted: false, family: null,
    verdict: { kind: 'cappable' }, rims: [{ role: 'outer', planar: true, closed: true, cappable: true, perimeter: 4, extent: 1, edges: 4 }],
    branching_vertices: 0, islands: 1,
  }
  const report = vi.fn()
  const lastImport = vi.fn(() => new BigUint64Array([4n]))
  let fakeFileHost: FileHost
  const defaultSummary = m.health_summary_json
  const defaultImportSkp = mockScene.import_skp

  beforeEach(() => {
    vi.clearAllMocks()
    setTrayLayout(DEFAULT_TRAY_LAYOUT)
    report.mockImplementation(() =>
      JSON.stringify({ rows: [OPEN_ROW], families: [], counts: { objects: 4, solids: 3, flat_sheets: 0, bent_sheets: 0, cappable: 1, holes: 0, mixed: 0, non_manifold: 0 } }),
    )
    m.health_report_json = report
    m.last_import_object_ids = lastImport
    m.health_summary_json = () =>
      JSON.stringify({
        counts: { objects: 4, solids: 3, flat_sheets: 0, bent_sheets: 0, cappable: 1, holes: 0, mixed: 0, non_manifold: 0 },
        open: [['4', 'cappable', false]],
      })
    fakeFileHost = {
      open: vi.fn(),
      save: vi.fn(),
      saveAs: vi.fn(),
      openForImport: vi.fn().mockResolvedValue({ kind: 'skp', name: 'house.skp', bytes: new Uint8Array() }),
      openAny: vi.fn(),
      exportBinary: vi.fn(),
    }
    vi.mocked(makeFileHost).mockReturnValue(fakeFileHost)
  })

  afterEach(() => {
    m.health_summary_json = defaultSummary
    mockScene.import_skp = defaultImportSkp
    delete m.health_report_json
    delete m.last_import_object_ids
    vi.mocked(makeFileHost).mockReset()
  })

  it('the status badge is neutral and opens the Model Health window; it never opens the wizard', async () => {
    await renderAndLoad()
    expect(screen.queryByRole('dialog', { name: 'Make Solid' })).not.toBeInTheDocument()
    const badge = await waitFor(() => {
      const el = document.querySelector('[data-health-badge="open"]')
      if (el === null) throw new Error('no badge yet')
      return el as HTMLElement
    })
    expect(badge.textContent).toBe('4 objects · 1 not solid')
    expect(badge).toHaveAttribute('title', "List the objects that aren't solid")
    expect(badge.style.background).toBe('var(--surface-overlay)')
    expect(badge.style.color).toBe('var(--text-secondary)')
    expect(screen.queryByRole('dialog', { name: 'Model Health' })).not.toBeInTheDocument()
    fireEvent.click(badge)
    expect(await screen.findByRole('dialog', { name: 'Model Health' })).toBeInTheDocument()
    expect(screen.queryByRole('dialog', { name: 'Make Solid' })).not.toBeInTheDocument()
  })

  it('Mend shows the busy card and lets it paint before the kernel call starts', async () => {
    report.mockImplementation(() =>
      JSON.stringify({
        rows: [{ ...OPEN_ROW, verdict: { kind: 'non_manifold' }, branching_vertices: 2 }],
        families: [],
        counts: { objects: 4, solids: 3, flat_sheets: 0, bent_sheets: 0, cappable: 0, holes: 0, mixed: 0, non_manifold: 1 },
      }),
    )
    m.mend_census_json = () =>
      JSON.stringify({ weld: 0.000002, weld_vertices: 12, folds: 0, branching_vertices: 2, islands: 1, filled_rims: 0 })
    resetHealthReportCache()
    let cardWhenKernelRan: boolean | null = null
    m.api_connection_open = vi.fn(() => {
      // runBatch's first call: the card must already be on screen.
      cardWhenKernelRan = document.body.textContent?.includes('Mending…') ?? false
      throw new Error('stop here')
    })
    try {
      await renderAndLoad()
      const badge = await waitFor(() => {
        const el = document.querySelector('[data-health-badge="open"]')
        if (el === null) throw new Error('no badge yet')
        return el as HTMLElement
      })
      fireEvent.click(badge)
      await screen.findByRole('dialog', { name: 'Model Health' })
      fireEvent.click(document.querySelector('[data-health-row="4"]') as HTMLElement)
      fireEvent.click(await screen.findByRole('button', { name: 'Mend' }))
      // Card is up, kernel not yet touched.
      expect(screen.getByText('Mending…')).toBeTruthy()
      expect(m.api_connection_open).not.toHaveBeenCalled()
      await waitFor(() => expect(m.api_connection_open).toHaveBeenCalledTimes(1))
      expect(cardWhenKernelRan).toBe(true)
      await waitFor(() => expect(screen.queryByText('Mending…')).toBeNull())
    } finally {
      delete m.mend_census_json
      delete m.api_connection_open
      resetHealthReportCache()
    }
  })

  it('Mend drops a key pressed during the work even though it is delivered after, and keeps keys pressed later', async () => {
    report.mockImplementation(() =>
      JSON.stringify({
        rows: [{ ...OPEN_ROW, verdict: { kind: 'non_manifold' }, branching_vertices: 2 }],
        families: [],
        counts: { objects: 4, solids: 3, flat_sheets: 0, bent_sheets: 0, cappable: 0, holes: 0, mixed: 0, non_manifold: 1 },
      }),
    )
    m.mend_census_json = () =>
      JSON.stringify({ weld: 0.000002, weld_vertices: 12, folds: 0, branching_vertices: 2, islands: 1, filled_rims: 0 })
    resetHealthReportCache()
    let pressedDuringWork = 0
    m.api_connection_open = vi.fn(() => {
      // A key the user pressed while the main thread was frozen: its
      // stamp precedes the end of the work.
      pressedDuringWork = performance.now()
      throw new Error('stop here')
    })
    const undos: number[] = []
    const onKey = (ev: KeyboardEvent) => {
      if (ev.key === 'z' && ev.ctrlKey) undos.push(ev.timeStamp)
    }
    const keyAt = (timeStamp: number) => {
      const ev = new KeyboardEvent('keydown', { key: 'z', ctrlKey: true, bubbles: true, cancelable: true })
      Object.defineProperty(ev, 'timeStamp', { value: timeStamp })
      document.body.dispatchEvent(ev)
    }
    window.addEventListener('keydown', onKey)
    // Hold the swallower's 100 ms removal so a slow machine can't run it
    // between the work ending and this test's dispatches.
    const held: Array<() => void> = []
    const realSetTimeout = window.setTimeout.bind(window)
    const timerSpy = vi.spyOn(window, 'setTimeout').mockImplementation(((fn: () => void, ms?: number, ...rest: unknown[]) => {
      if (ms === 100 && String(fn).includes('removeEventListener')) {
        held.push(fn)
        return 0
      }
      return realSetTimeout(fn, ms, ...rest)
    }) as typeof window.setTimeout)
    try {
      await renderAndLoad()
      const badge = await waitFor(() => {
        const el = document.querySelector('[data-health-badge="open"]')
        if (el === null) throw new Error('no badge yet')
        return el as HTMLElement
      })
      fireEvent.click(badge)
      await screen.findByRole('dialog', { name: 'Model Health' })
      fireEvent.click(document.querySelector('[data-health-row="4"]') as HTMLElement)
      fireEvent.click(await screen.findByRole('button', { name: 'Mend' }))
      await waitFor(() => expect(m.api_connection_open).toHaveBeenCalledTimes(1))
      await waitFor(() => expect(screen.queryByText('Mending…')).toBeNull())
      // The queued key arrives after the work finished: still swallowed.
      keyAt(pressedDuringWork)
      expect(undos).toEqual([])
      // A key pressed after the work ended goes through.
      keyAt(performance.now() + 1)
      expect(undos).toHaveLength(1)
      // Once the window closes, even a stale stamp gets through.
      expect(held).toHaveLength(1)
      held[0]()
      keyAt(pressedDuringWork)
      expect(undos).toHaveLength(2)
    } finally {
      timerSpy.mockRestore()
      window.removeEventListener('keydown', onKey)
      delete m.mend_census_json
      delete m.api_connection_open
      resetHealthReportCache()
    }
  })

  it('the badge with every object solid is plain and neutral, not a button', async () => {
    m.health_summary_json = () =>
      JSON.stringify({
        counts: { objects: 4, solids: 4, flat_sheets: 0, bent_sheets: 0, cappable: 0, holes: 0, mixed: 0, non_manifold: 0 },
        open: [],
      })
    await renderAndLoad()
    const label = await screen.findByText('4 objects ✓ solid')
    expect(label.tagName).toBe('SPAN')
    expect((label as HTMLElement).style.background).toBe('var(--surface-overlay)')
  })

  it('Object ▸ Make Solid… with nothing selected opens it on the whole model', async () => {
    await renderAndLoad()
    fireEvent.click(screen.getByRole('button', { name: /^object$/i }))
    fireEvent.mouseDown(menubar().getByText('Make Solid…'))
    expect(await screen.findByRole('dialog', { name: 'Make Solid' })).toBeInTheDocument()
    expect(screen.getByRole('heading', { name: 'Make this model solid' })).toBeInTheDocument()
    expect(report).toHaveBeenLastCalledWith(null)
    expect(screen.queryByRole('dialog', { name: 'Model Health' })).not.toBeInTheDocument()
  })

  describe('the Model Health window', () => {
    const setFramingInset = vi.fn()
    const setHealthOverlay = vi.fn()
    const fakeViewportApi = {
      setFramingInset,
      setHealthOverlay,
      clearIsolation: vi.fn(),
      isolate: vi.fn(),
      getEffectiveHiddenIds: () => ({ objects: [], instances: [] }),
    }
    beforeEach(() => {
      vi.mocked(Viewport).mockImplementation(((props: { apiRef?: { current: unknown } }) => {
        if (props.apiRef !== undefined) props.apiRef.current = fakeViewportApi
        return null
      }) as never)
    })
    afterEach(() => {
      vi.mocked(Viewport).mockImplementation((() => null) as never)
    })
    const openFromObjectMenu = () => {
      fireEvent.click(screen.getByRole('button', { name: /^object$/i }))
      fireEvent.mouseDown(menubar().getByText('Model Health…'))
    }

    it('is closed at launch and is not a tray section', async () => {
      await renderAndLoad()
      expect(screen.queryByRole('dialog', { name: 'Model Health' })).not.toBeInTheDocument()
      expect(screen.queryByRole('button', { name: /^model health$/i })).not.toBeInTheDocument()
      expect(document.querySelector('[data-tray-section-body="Model Health"]')).toBeNull()
      expect(report).not.toHaveBeenCalled()
    })

    it('is no longer in the View menu', async () => {
      await renderAndLoad()
      fireEvent.click(screen.getByRole('button', { name: /^view$/i }))
      expect(menubar().getByText('Changes')).toBeInTheDocument()
      expect(menubar().queryByText('Model Health')).not.toBeInTheDocument()
      expect(menubar().queryByText('Model Health…')).not.toBeInTheDocument()
    })

    it('Object ▸ Model Health… opens it, and opening again keeps one window', async () => {
      await renderAndLoad()
      openFromObjectMenu()
      const win = await screen.findByRole('dialog', { name: 'Model Health' })
      expect(win).toHaveAttribute('aria-modal', 'false')
      expect(win).toHaveAttribute('data-model-health-window')
      expect(within(win).getByText('Wall')).toBeInTheDocument()
      // Opening again brings the same window forward: it takes focus back.
      screen.getByRole('button', { name: /^object$/i }).focus()
      openFromObjectMenu()
      expect(screen.getAllByRole('dialog', { name: 'Model Health' })).toHaveLength(1)
      await waitFor(() => expect(screen.getByRole('dialog', { name: 'Model Health' })).toHaveFocus())
    })

    it('closing it ends only an isolation it made, never one from elsewhere', async () => {
      await renderAndLoad()
      // Nothing isolated by the window: closing it leaves isolation alone
      // (the Make Solid wizard's, say).
      openFromObjectMenu()
      let win = await screen.findByRole('dialog', { name: 'Model Health' })
      fakeViewportApi.clearIsolation.mockClear()
      fireEvent.click(within(win).getByRole('button', { name: 'Close' }))
      expect(fakeViewportApi.clearIsolation).not.toHaveBeenCalled()
      // A row it isolated: closing it ends that isolation.
      openFromObjectMenu()
      win = await screen.findByRole('dialog', { name: 'Model Health' })
      fakeViewportApi.isolate.mockClear()
      fireEvent.click(within(win).getByText('Wall'))
      expect(fakeViewportApi.isolate).toHaveBeenCalled()
      // The row now shows its own Close (cap) button: use the title bar's ✕.
      fireEvent.click(win.querySelector('[data-floating-window-title] button')!)
      expect(fakeViewportApi.clearIsolation).toHaveBeenCalledTimes(1)
    })

    it('the ✕ closes it: the panel unmounts and its overlay clears', async () => {
      await renderAndLoad()
      openFromObjectMenu()
      const win = await screen.findByRole('dialog', { name: 'Model Health' })
      expect(win.querySelector('[data-model-health]')).not.toBeNull()
      setHealthOverlay.mockClear()
      fireEvent.click(within(win).getByRole('button', { name: 'Close' }))
      expect(screen.queryByRole('dialog', { name: 'Model Health' })).not.toBeInTheDocument()
      expect(document.querySelector('[data-model-health]')).toBeNull()
      expect(setHealthOverlay).toHaveBeenLastCalledWith(null)
    })

    it('reports the side it covers to the camera framing, and clears it on close', async () => {
      const cw = vi.spyOn(HTMLElement.prototype, 'clientWidth', 'get').mockReturnValue(1000)
      const ch = vi.spyOn(HTMLElement.prototype, 'clientHeight', 'get').mockReturnValue(700)
      try {
        window.localStorage.removeItem('hew.ui.modelHealthWindow')
        await renderAndLoad()
        setFramingInset.mockClear()
        openFromObjectMenu()
        const win = await screen.findByRole('dialog', { name: 'Model Health' })
        // Default place: 340 wide, 12 px from the right edge of a 1000 px viewport.
        await waitFor(() => expect(setFramingInset).toHaveBeenLastCalledWith(352, 0))
        fireEvent.click(within(win).getByRole('button', { name: 'Close' }))
        await waitFor(() => expect(setFramingInset).toHaveBeenLastCalledWith(0, 0))
      } finally {
        cw.mockRestore()
        ch.mockRestore()
        window.localStorage.removeItem('hew.ui.modelHealthWindow')
      }
    })
  })

  const importHouse = async () => {
    mockScene.import_skp = vi.fn(() => ({
      objects_created: 4,
      lines_added: 0,
      watertight: 3,
      leaky: 1,
      health: { objects: 4, solids: 3, flat_sheets: 0, bent_sheets: 0, cappable: 1, holes: 0, mixed: 0, non_manifold: 0, seam_families: 0 },
      skipped: [] as { name: string; reason: string }[],
      textures_missing: [] as string[],
      warnings: [] as string[],
    }))
    await renderAndLoad()
    fireEvent.click(screen.getByRole('button', { name: /^file$/i }))
    fireEvent.mouseDown(menubar().getByText('Import…'))
    const dialog = await screen.findByRole('dialog', { name: /import report/i })
    expect(dialog).toHaveTextContent('Imported 4 objects. 3 are solid. The other one is a panel, a sheet, or an open shape')
    return dialog
  }

  it('the import report\'s Make Solid… opens the wizard on the last import', async () => {
    const dialog = await importHouse()
    fireEvent.click(within(dialog).getByRole('button', { name: 'Make Solid…' }))
    expect(await screen.findByRole('dialog', { name: 'Make Solid' })).toBeInTheDocument()
    expect(screen.queryByRole('dialog', { name: /import report/i })).not.toBeInTheDocument()
    expect(lastImport).toHaveBeenCalled()
    expect(report).toHaveBeenLastCalledWith(BigUint64Array.from([4n]))
    expect(screen.getByRole('heading', { name: 'Make this import solid' })).toBeInTheDocument()
  })

  it('OK just closes the report; the wizard never opens on its own', async () => {
    const dialog = await importHouse()
    const ok = within(dialog).getByRole('button', { name: 'OK' })
    expect(ok).toHaveFocus()
    fireEvent.click(ok)
    expect(screen.queryByRole('dialog', { name: /import report/i })).not.toBeInTheDocument()
    expect(screen.queryByRole('dialog', { name: 'Make Solid' })).not.toBeInTheDocument()
  })

  it('the STL warning\'s Make Solid… cancels the export and opens the wizard on the offenders', async () => {
    const defaults = { ids: mockScene.object_ids, solid: mockScene.object_solid, name: mockScene.object_name }
    mockScene.object_ids = () => new BigUint64Array([4n, 5n])
    mockScene.object_solid = () => false
    mockScene.object_name = ((id: bigint) => (id === 4n ? 'Wall' : 'Roof')) as typeof mockScene.object_name
    try {
      await renderAndLoad()
      fireEvent.click(screen.getByRole('button', { name: /^file$/i }))
      fireEvent.mouseDown(menubar().getByText('Export…'))
      const exportDialog = await screen.findByRole('dialog', { name: 'Export' })
      fireEvent.change(within(exportDialog).getByLabelText('Format'), { target: { value: 'stl' } })
      fireEvent.click(within(exportDialog).getByRole('button', { name: 'Export' }))
      const warning = await screen.findByRole('dialog', { name: /export stl warning/i })
      expect(warning).toHaveTextContent("These objects aren't solid, so the STL may not print cleanly:")
      expect(within(warning).getByRole('button', { name: 'Export Anyway' })).toHaveFocus()
      fireEvent.click(within(warning).getByRole('button', { name: 'Make Solid…' }))
      expect(await screen.findByRole('dialog', { name: 'Make Solid' })).toBeInTheDocument()
      expect(screen.queryByRole('dialog', { name: /export stl warning/i })).not.toBeInTheDocument()
      // KB-6: the objects were never selected, so the window must not say so.
      expect(screen.getByRole('heading', { name: 'Make these objects solid' })).toBeInTheDocument()
      expect(screen.queryByText(/you selected/)).not.toBeInTheDocument()
      expect(report).toHaveBeenLastCalledWith(BigUint64Array.from([4n, 5n]))
    } finally {
      mockScene.object_ids = defaults.ids
      mockScene.object_solid = defaults.solid
      mockScene.object_name = defaults.name
    }
  })
})

describe('App — tool rail tool switching', () => {
  beforeEach(() => {
    vi.clearAllMocks()
  })

  it('clicking a rail row activates that tool (reflected in Tools menu)', async () => {
    await renderAndLoad()
    // Click the Push/Pull rail row
    fireEvent.click(screen.getByTitle('Push/Pull (P)'))
    // Open the Tools menu
    fireEvent.click(screen.getByRole('button', { name: /^tools$/i }))
    // Push/Pull should now have a checkmark. Scope to the menu bar — the
    // tool rail also renders a visible "Push/Pull" text node now, so
    // a bare screen.getByText is ambiguous.
    const pushPullItem = menubar().getByText('Push/Pull').closest('div')
    expect(pushPullItem?.textContent).toContain('✓')
  })

  it('switching to a new tool clears the checkmark on the previous tool', async () => {
    await renderAndLoad()
    // Activate Rectangle, then switch to Move
    fireEvent.click(screen.getByTitle('Rectangle (R)'))
    fireEvent.click(screen.getByTitle('Move (M)'))
    // Rectangle lives in the Draw menu — it should no longer be checked.
    fireEvent.click(screen.getByRole('button', { name: /^draw$/i }))
    const rectangleItem = menubar().getByText('Rectangle').closest('div')
    expect(rectangleItem?.textContent).not.toContain('✓')
    // Move lives in the Tools menu — it should now be checked (opening Tools
    // closes the Draw dropdown).
    fireEvent.click(screen.getByRole('button', { name: /^tools$/i }))
    const moveItem = menubar().getByText('Move').closest('div')
    expect(moveItem?.textContent).toContain('✓')
  })
})

describe('App — Camera menu/rail check-state after a walkthrough handoff (playtest finding 2)', () => {
  beforeEach(() => {
    vi.clearAllMocks()
  })

  /** The props App handed the (mocked) Viewport on its last render — mirrors
   * `latestViewportProps`'s pattern in the Section Plane describe block
   * above. `onInternalToolChange` is what the REAL Viewport's switchToolRef
   * calls, at the end of EVERY invocation, with the tool that just actually
   * became active — an explicit prop-driven switch, an auto-handoff, an
   * Escape-to-Select, or a one-shot revert alike. Simulating that call here
   * stands in for the internal transition the mock can't run itself
   * (Viewport/three.js don't work under jsdom); it is what makes
   * `activeTool` — and therefore every menu checkmark, the rail highlight,
   * and the contextual dock, which all read it directly — truthful. */
  function latestViewportToolProps(): {
    onInternalToolChange?: (name: string) => void
    activeTool?: string
    activeToolSeq?: number
  } {
    const calls = vi.mocked(Viewport).mock.calls
    return calls[calls.length - 1][0] as never
  }

  function openCameraMenu() {
    fireEvent.click(screen.getByRole('button', { name: /^camera$/i }))
  }

  // CheckMenuItem commits on mousedown, not click (so the outside-mousedown
  // closer can't race it) — same as the existing "clicking Draw > Arc"
  // test below. `getByText` still matches the label alone once checked:
  // the checkmark lives in its OWN nested `<span>`, and RTL's default text
  // matching only considers an element's DIRECT text-node children, not
  // descendants' — the wrapping label span's checkmark sibling is excluded.
  function clickMenuItem(label: string): void {
    fireEvent.mouseDown(menubar().getByText(label))
  }

  function isChecked(label: string): boolean {
    return (menubar().getByText(label).closest('div')?.textContent ?? '').includes('✓')
  }

  /** What the REAL Viewport's switchToolRef does at the end of EVERY
   * invocation: report the tool that's now actually active through
   * `onInternalToolChange`. The mock can't run switchToolRef itself, so an
   * explicit reselect (which Viewport would immediately re-confirm this
   * way) needs it simulated by hand too. */
  function reportToolChange(name: string): void {
    const { onInternalToolChange } = latestViewportToolProps()
    act(() => { onInternalToolChange?.(name) })
  }

  it('shows Look Around checked (not Position Camera) after the real auto-handoff, and nothing checked after Escape', async () => {
    await renderAndLoad()

    openCameraMenu()
    clickMenuItem('Position Camera') // closes the menu (withClose)
    reportToolChange('Position Camera') // what the real switchToolRef reports on activation
    openCameraMenu()
    expect(isChecked('Position Camera')).toBe(true)

    // The auto-handoff: Position Camera places the eye then switches itself
    // to Look Around via switchToolRef, which now reports the change through
    // onInternalToolChange too — App's `activeTool` state is told, not just
    // the status-bar signal. No menu interaction happens here, so the menu
    // (already open) stays open.
    reportToolChange('Look Around')
    expect(isChecked('Look Around')).toBe(true)
    expect(isChecked('Position Camera')).toBe(false)

    // Escape returns to Select the same way (switchToolRef →
    // onInternalToolChange) — the Camera group should show NOTHING checked.
    reportToolChange('Select')
    expect(isChecked('Look Around')).toBe(false)
    expect(isChecked('Position Camera')).toBe(false)
    expect(isChecked('Walk')).toBe(false)
  })

  it('re-choosing the (visually unchecked, but state-stale) Position Camera entry is NOT a no-op', async () => {
    await renderAndLoad()

    openCameraMenu()
    clickMenuItem('Position Camera') // closes the menu (withClose)
    reportToolChange('Position Camera')
    const seqAfterFirstActivation = latestViewportToolProps().activeToolSeq

    // Simulate the auto-handoff exactly as above — `activeTool` now follows
    // it immediately, becoming 'Look Around'.
    reportToolChange('Look Around')

    // Re-choosing "Position Camera" from the menu: without `toolActivationSeq`
    // forcing it through, a plain setState('Position Camera') would be a
    // completely ordinary (non-stale) state change here and WOULD re-render
    // regardless — so this test's real job is confirming the seq counter
    // still advances on every explicit reselect, the behavior
    // `toolActivationSeq` exists to guarantee independent of whether
    // `activeTool` happened to already match.
    openCameraMenu()
    clickMenuItem('Position Camera') // closes the menu again
    const seqAfterReselect = latestViewportToolProps().activeToolSeq
    expect(seqAfterReselect).toBeGreaterThan(seqAfterFirstActivation ?? -1)

    // The real switchToolRef would immediately re-confirm the activation.
    reportToolChange('Position Camera')

    // And the menu now shows it checked again.
    openCameraMenu()
    expect(isChecked('Position Camera')).toBe(true)
  })

  it('finding A: Escape from Look Around highlights Select in the tool rail too, not just the menus', async () => {
    await renderAndLoad()

    openCameraMenu()
    clickMenuItem('Position Camera')
    reportToolChange('Position Camera')
    reportToolChange('Look Around') // auto-handoff

    // Escape-to-Select — the rail (which reads `activeTool` directly, not a
    // menu-only derivation) must pick this up exactly like the menus do.
    reportToolChange('Select')
    expect(screen.getByTitle('Select (Spc)')).toHaveAttribute('aria-checked', 'true')
  })
})

describe('App — keyboard shortcuts', () => {
  beforeEach(() => {
    vi.clearAllMocks()
  })

  it('Space activates the Select tool', async () => {
    await renderAndLoad()
    // First switch away from Select so we can detect the change
    fireEvent.click(screen.getByTitle('Rectangle (R)'))
    // Now press Space
    fireEvent.keyDown(document, { key: ' ' })
    // Open Tools menu and check Select has the checkmark
    fireEvent.click(screen.getByRole('button', { name: /^tools$/i }))
    const selectItem = menubar().getByText('Select').closest('div')
    expect(selectItem?.textContent).toContain('✓')
  })

  it('bare R activates the Rectangle tool (SketchUp-for-Windows scheme)', async () => {
    await renderAndLoad()
    fireEvent.keyDown(document, { key: 'r' })
    // Rectangle lives in the Draw menu, not Tools.
    fireEvent.click(screen.getByRole('button', { name: /^draw$/i }))
    const rectangleItem = menubar().getByText('Rectangle').closest('div')
    expect(rectangleItem?.textContent).toContain('✓')
  })

  it('a composing keystroke never switches tools, and the physical key wins over the produced character', async () => {
    await renderAndLoad()
    // Japanese IME mid-composition: Chromium reports key "Process" with
    // isComposing; nothing may dispatch.
    fireEvent.keyDown(document, { key: 'Process', code: 'KeyR', isComposing: true })
    fireEvent.click(screen.getByRole('button', { name: /^draw$/i }))
    expect(menubar().getByText('Rectangle').closest('div')?.textContent).not.toContain('✓')
    fireEvent.keyDown(document, { key: 'Escape' })
    // IME off but a full-width character produced: the physical R key still
    // means Rectangle.
    fireEvent.keyDown(document, { key: 'ｒ', code: 'KeyR' })
    fireEvent.click(screen.getByRole('button', { name: /^draw$/i }))
    expect(menubar().getByText('Rectangle').closest('div')?.textContent).toContain('✓')
  })

  it('bare A activates the Arc tool (SketchUp-for-Windows arc key)', async () => {
    await renderAndLoad()
    fireEvent.keyDown(document, { key: 'a' })
    // Arc lives in the Draw menu.
    fireEvent.click(screen.getByRole('button', { name: /^draw$/i }))
    const arcItem = menubar().getByText('Arc').closest('div')
    expect(arcItem?.textContent).toContain('✓')
  })

  it('a key bound in Settings ▸ Controls runs its command and shows in the menus', async () => {
    try {
      await renderAndLoad()
      act(() => {
        setChords('tool-dimension', ['D'])
        setChords('tool-rectangle', [])
      })
      fireEvent.keyDown(document, { key: 'd', code: 'KeyD' })
      fireEvent.click(screen.getByRole('button', { name: /^tools$/i }))
      const dimension = menubar().getByText('Dimension').closest('div')
      expect(dimension?.textContent).toContain('✓')
      expect(dimension?.textContent).toContain('D')
      fireEvent.keyDown(document, { key: 'Escape' })
      // Rectangle's R was removed: the key now does nothing.
      fireEvent.keyDown(document, { key: 'r', code: 'KeyR' })
      fireEvent.click(screen.getByRole('button', { name: /^draw$/i }))
      expect(menubar().getByText('Rectangle').closest('div')?.textContent).not.toContain('✓')
    } finally {
      resetAllChords()
    }
  })

  it('clicking Draw > Arc activates the Arc tool', async () => {
    await renderAndLoad()
    fireEvent.click(screen.getByRole('button', { name: /^draw$/i }))
    // CheckMenuItem commits on mousedown (so the outside-mousedown closer
    // can't race it), not click.
    fireEvent.mouseDown(menubar().getByText('Arc'))
    // Re-open the Draw menu — Arc should now be checked.
    fireEvent.click(screen.getByRole('button', { name: /^draw$/i }))
    const arcItem = menubar().getByText('Arc').closest('div')
    expect(arcItem?.textContent).toContain('✓')
  })

  it('bare M activates the Move tool (SketchUp-for-Windows scheme)', async () => {
    await renderAndLoad()
    fireEvent.keyDown(document, { key: 'm' })
    fireEvent.click(screen.getByRole('button', { name: /^tools$/i }))
    const moveItem = menubar().getByText('Move').closest('div')
    expect(moveItem?.textContent).toContain('✓')
  })

  it('bare H activates the Pan camera tool (SketchUp camera keys)', async () => {
    await renderAndLoad()
    fireEvent.keyDown(document, { key: 'h' })
    // The bare-letter shortcut goes through `activateTool('Pan')`, which
    // sets `activeTool` directly — every menu checkmark (Camera included)
    // reads `activeTool` itself now, with no separate derivation step, so
    // no simulated Viewport callback is needed to see it reflected here.
    fireEvent.click(screen.getByRole('button', { name: /^camera$/i }))
    const panItem = menubar().getByText('Pan').closest('div')
    expect(panItem?.textContent).toContain('✓')
  })

  it('modified letters do not hit the bare-letter tools (Ctrl+R is not Rectangle)', async () => {
    await renderAndLoad()
    fireEvent.keyDown(document, { key: 'r', ctrlKey: true })
    fireEvent.click(screen.getByRole('button', { name: /^draw$/i }))
    const rectItem = menubar().getByText('Rectangle').closest('div')
    expect(rectItem?.textContent).not.toContain('✓')
  })

  it('Ctrl+/ opens the command palette', async () => {
    await renderAndLoad()
    expect(screen.queryByRole('dialog', { name: /command palette/i })).not.toBeInTheDocument()
    fireEvent.keyDown(document, { key: '/', ctrlKey: true })
    expect(screen.getByRole('dialog', { name: /command palette/i })).toBeInTheDocument()
  })

  it('Cmd+/ opens the command palette (the same key on a Mac)', async () => {
    await renderAndLoad()
    fireEvent.keyDown(document, { key: '/', metaKey: true })
    expect(screen.getByRole('dialog', { name: /command palette/i })).toBeInTheDocument()
  })

  // Ctrl+K was the documented key before `/` unified the binding across
  // platforms; it stays wired so the muscle memory (and the e2e specs that
  // still press it) keep working.
  it('Ctrl+K still opens the command palette as a legacy alias', async () => {
    await renderAndLoad()
    fireEvent.keyDown(document, { key: 'k', ctrlKey: true })
    expect(screen.getByRole('dialog', { name: /command palette/i })).toBeInTheDocument()
  })

  it('selecting a palette result runs the same action as its rail row', async () => {
    await renderAndLoad()
    fireEvent.keyDown(document, { key: 'k', ctrlKey: true })
    fireEvent.change(screen.getByPlaceholderText(/search tools, actions, help/i), { target: { value: 'rotate' } })
    // Scope to the dialog — the rail underneath also renders a "Rotate" row.
    fireEvent.click(within(screen.getByRole('dialog')).getByText('Rotate'))
    // Palette closes and the same menuActionRef dispatch the rail/menu use ran.
    expect(screen.queryByRole('dialog', { name: /command palette/i })).not.toBeInTheDocument()
    fireEvent.click(screen.getByRole('button', { name: /^tools$/i }))
    const rotateItem = menubar().getByText('Rotate').closest('div')
    expect(rotateItem?.textContent).toContain('✓')
  })
})

describe('App — panel toggle', () => {
  beforeEach(() => {
    vi.clearAllMocks()
  })

  it('Ctrl+Shift+I collapses the Outliner tray section', async () => {
    await renderAndLoad()
    expect(screen.getByRole('button', { name: /outliner/i })).toHaveAttribute('aria-expanded', 'true')
    fireEvent.keyDown(document, { key: 'I', ctrlKey: true, shiftKey: true })
    await waitFor(() =>
      expect(screen.getByRole('button', { name: /outliner/i })).toHaveAttribute('aria-expanded', 'false'),
    )
  })

  it('Ctrl+Shift+I re-expands the Outliner section when pressed again', async () => {
    await renderAndLoad()
    fireEvent.keyDown(document, { key: 'I', ctrlKey: true, shiftKey: true })
    await waitFor(() =>
      expect(screen.getByRole('button', { name: /outliner/i })).toHaveAttribute('aria-expanded', 'false'),
    )
    fireEvent.keyDown(document, { key: 'I', ctrlKey: true, shiftKey: true })
    await waitFor(() =>
      expect(screen.getByRole('button', { name: /outliner/i })).toHaveAttribute('aria-expanded', 'true'),
    )
  })

  it('clicking the Outliner section header collapses it (the tray has no close button)', async () => {
    await renderAndLoad()
    fireEvent.click(screen.getByRole('button', { name: /outliner/i }))
    await waitFor(() =>
      expect(screen.getByRole('button', { name: /outliner/i })).toHaveAttribute('aria-expanded', 'false'),
    )
  })

  it('View menu checkmark tracks the Model Info visibility', async () => {
    await renderAndLoad()
    // Initially showModelInfo=true — View > Model Info has checkmark
    fireEvent.click(screen.getByRole('button', { name: /^view$/i }))
    const modelInfoItem = menubar().getByText('Model Info').closest('div')
    expect(modelInfoItem?.textContent).toContain('✓')

    // Toggle off via keyboard
    fireEvent.keyDown(document, { key: 'I', ctrlKey: true, shiftKey: true })
    // Close the open dropdown first (fireEvent.mouseDown on outside element)
    fireEvent.mouseDown(document.body)
    // Re-open View menu
    await waitFor(() => {
      fireEvent.click(screen.getByRole('button', { name: /^view$/i }))
      const item = menubar().getByText('Model Info').closest('div')
      expect(item?.textContent).not.toContain('✓')
    })
  })
})

describe('App — tray layout persistence', () => {
  beforeEach(() => {
    vi.clearAllMocks()
  })

  it('restores each tray section\'s collapsed/expanded state from the persisted layout', async () => {
    setTrayLayout({ modelInfo: false, objectInfo: false, materials: true, components: false, tags: false, scenes: false, changes: false })
    await renderAndLoad()
    expect(screen.getByRole('button', { name: /outliner/i })).toHaveAttribute('aria-expanded', 'false')
    expect(screen.getByRole('button', { name: /object info/i })).toHaveAttribute('aria-expanded', 'false')
    expect(screen.getByRole('button', { name: /^materials$/i })).toHaveAttribute('aria-expanded', 'true')
    expect(screen.getByRole('button', { name: /^tags$/i })).toHaveAttribute('aria-expanded', 'false')
  })

  it('collapsing a section via its header persists to the trayLayout singleton', async () => {
    await renderAndLoad()
    expect(getTrayLayout().modelInfo).toBe(true)
    fireEvent.click(screen.getByRole('button', { name: /outliner/i }))
    await waitFor(() => expect(getTrayLayout().modelInfo).toBe(false))
    // The other sections are untouched.
    expect(getTrayLayout().objectInfo).toBe(true)
    expect(getTrayLayout().materials).toBe(false)
    expect(getTrayLayout().components).toBe(false)
    expect(getTrayLayout().tags).toBe(false)
  })

  it('the Ctrl+Shift+I shortcut also persists (shortcuts keep working unchanged)', async () => {
    await renderAndLoad()
    fireEvent.keyDown(document, { key: 'I', ctrlKey: true, shiftKey: true })
    await waitFor(() => expect(getTrayLayout().modelInfo).toBe(false))
  })

  it('expanding the Components section persists to the trayLayout singleton', async () => {
    await renderAndLoad()
    expect(getTrayLayout().components).toBe(false)
    fireEvent.click(screen.getByRole('button', { name: /^components$/i }))
    await waitFor(() => expect(getTrayLayout().components).toBe(true))
  })

  it('the Ctrl+Shift+M shortcut also toggles the Components section', async () => {
    await renderAndLoad()
    fireEvent.keyDown(document, { key: 'M', ctrlKey: true, shiftKey: true })
    await waitFor(() => expect(getTrayLayout().components).toBe(true))
  })
})

describe('App — hiding the tray and compacting the tool rail', () => {
  beforeEach(() => {
    vi.clearAllMocks()
  })
  // Both are persisted; clear them so later suites start with the default
  // shell (tray shown, rail labeled).
  afterEach(() => {
    window.localStorage.removeItem('hew.trayCollapsed')
    window.localStorage.removeItem('hew.railNarrow')
    window.localStorage.removeItem('hew.dockHidden')
  })

  const tray = () => screen.queryByRole('complementary', { name: 'Tray' })
  /** Opens the View menu (closing whatever menu is already open — a click
   *  on an open trigger would toggle it shut) and returns an item's row. */
  const viewItem = (label: string) => {
    fireEvent.mouseDown(document.body)
    fireEvent.click(screen.getByRole('button', { name: /^view$/i }))
    return menubar().getByText(label, { exact: true }).closest('div')!
  }

  it('View ▸ Tray hides the tray and the Show tray tab brings it back', async () => {
    await renderAndLoad()
    expect(viewItem('Tray').textContent).toContain('✓')
    fireEvent.mouseDown(viewItem('Tray'))
    await waitFor(() => expect(tray()).toBeNull())
    expect(window.localStorage.getItem('hew.trayCollapsed')).toBe('1')
    expect(viewItem('Tray').textContent).not.toContain('✓')
    fireEvent.mouseDown(document.body)
    fireEvent.click(screen.getByRole('button', { name: 'Show tray' }))
    await waitFor(() => expect(tray()).not.toBeNull())
    expect(screen.queryByRole('button', { name: 'Show tray' })).toBeNull()
  })

  it('takes no keyboard shortcut — Ctrl+\\ leaves the tray alone', async () => {
    await renderAndLoad()
    fireEvent.keyDown(document, { key: '\\', code: 'Backslash', ctrlKey: true })
    fireEvent.keyDown(document, { key: '\\', code: 'Backslash', metaKey: true })
    expect(tray()).not.toBeNull()
  })

  it('with the tray hidden, section check marks read unchecked and choosing one reopens the tray with it', async () => {
    await renderAndLoad()
    expect(screen.getByRole('button', { name: /outliner/i })).toHaveAttribute('aria-expanded', 'true')
    fireEvent.click(screen.getByRole('button', { name: 'Hide tray' }))
    await waitFor(() => expect(tray()).toBeNull())

    const item = viewItem('Model Info')
    expect(item.textContent).not.toContain('✓')
    fireEvent.mouseDown(item)
    await waitFor(() => expect(tray()).not.toBeNull())
    // Reopened with the section open — not toggled shut behind the scenes.
    expect(screen.getByRole('button', { name: /outliner/i })).toHaveAttribute('aria-expanded', 'true')
  })

  it('hiding the tray from a menu blurs a field focused inside it first, then focuses the Show tray tab', async () => {
    await renderAndLoad()
    const filter = screen.getByLabelText('Filter outliner')
    filter.focus()
    // Blur while still in the document — the moment a blur-to-commit field
    // (Object Info's Name, a dimension) saves what was typed.
    let blurredWhileMounted = false
    filter.addEventListener('blur', () => { blurredWhileMounted = filter.isConnected })
    // A menu item that doesn't move focus, as a macOS native accelerator
    // (or a WebKit menu click) doesn't.
    fireEvent.mouseDown(viewItem('Tray'))
    await waitFor(() => expect(tray()).toBeNull())
    expect(blurredWhileMounted).toBe(true)
    await waitFor(() => expect(screen.getByRole('button', { name: 'Show tray' })).toHaveFocus())

    // And back: showing it from the focused tab hands focus to Hide tray.
    fireEvent.click(screen.getByRole('button', { name: 'Show tray' }))
    await waitFor(() => expect(screen.getByRole('button', { name: 'Hide tray' })).toHaveFocus())
  })

  it('hiding the tray from elsewhere leaves focus where it was', async () => {
    await renderAndLoad()
    const view = screen.getByRole('button', { name: /^view$/i })
    view.focus()
    fireEvent.mouseDown(viewItem('Tray'))
    await waitFor(() => expect(tray()).toBeNull())
    expect(view).toHaveFocus()
  })

  it('closing a section from a menu blurs a field focused inside that section', async () => {
    await renderAndLoad()
    const filter = screen.getByLabelText('Filter outliner')
    filter.focus()
    let blurredWhileMounted = false
    filter.addEventListener('blur', () => { blurredWhileMounted = filter.isConnected })
    fireEvent.mouseDown(viewItem('Model Info'))
    await waitFor(() =>
      expect(screen.getByRole('button', { name: /outliner/i })).toHaveAttribute('aria-expanded', 'false'),
    )
    expect(blurredWhileMounted).toBe(true)
  })

  it('closing a different section leaves a focused field alone', async () => {
    await renderAndLoad()
    const filter = screen.getByLabelText('Filter outliner')
    filter.focus()
    fireEvent.mouseDown(viewItem('Object Info'))
    await waitFor(() =>
      expect(screen.getByRole('button', { name: /object info/i })).toHaveAttribute('aria-expanded', 'false'),
    )
    expect(filter).toHaveFocus()
  })

  it('View ▸ Compact Tool Rail compacts the rail and persists it', async () => {
    await renderAndLoad()
    expect(viewItem('Compact Tool Rail').textContent).not.toContain('✓')
    fireEvent.mouseDown(viewItem('Compact Tool Rail'))
    await waitFor(() => expect(screen.getByRole('button', { name: 'Expand tool rail' })).toBeInTheDocument())
    expect(window.localStorage.getItem('hew.railNarrow')).toBe('1')
    expect(viewItem('Compact Tool Rail').textContent).toContain('✓')
  })

  it('View ▸ Contextual Dock turns the dock off and back on, and persists it', async () => {
    await renderAndLoad()
    const dock = () => document.querySelector('[data-dock-context]')
    expect(dock()).not.toBeNull()
    expect(viewItem('Contextual Dock').textContent).toContain('✓')
    fireEvent.mouseDown(viewItem('Contextual Dock'))
    await waitFor(() => expect(dock()).toBeNull())
    expect(window.localStorage.getItem('hew.dockHidden')).toBe('1')
    expect(viewItem('Contextual Dock').textContent).not.toContain('✓')
    fireEvent.mouseDown(viewItem('Contextual Dock'))
    await waitFor(() => expect(dock()).not.toBeNull())
    expect(window.localStorage.getItem('hew.dockHidden')).toBe('0')
  })

  it('a dock turned off in an earlier session starts off', async () => {
    window.localStorage.setItem('hew.dockHidden', '1')
    await renderAndLoad()
    expect(document.querySelector('[data-dock-context]')).toBeNull()
  })
})

// ---------------------------------------------------------------------------
// App — hidden-by-default tags: seed from the document's tag registry on
// load, and persist the eye toggle back to it.
// ---------------------------------------------------------------------------

describe('App — hidden-by-default tag registry', () => {
  // mockScene is a shared singleton across the whole file — restore these
  // overridable methods after each test so other describe blocks (and other
  // tests here) always see the plain defaults.
  const defaultTagMetaPaths = mockScene.tag_meta_paths
  const defaultTagMetaHidden = mockScene.tag_meta_hidden
  const defaultNodeTags = mockScene.node_tags
  const defaultObjectIds = mockScene.object_ids

  beforeEach(() => {
    vi.clearAllMocks()
    setTrayLayout(DEFAULT_TRAY_LAYOUT)
  })

  afterEach(() => {
    mockScene.tag_meta_paths = defaultTagMetaPaths
    mockScene.tag_meta_hidden = defaultTagMetaHidden
    mockScene.node_tags = defaultNodeTags
    mockScene.object_ids = defaultObjectIds
    for (const k of ['guide_ids', 'guide_kind', 'guide_tags']) delete (mockScene as Record<string, unknown>)[k]
  })

  it('seeds hiddenTagPaths from the registry on File ▸ New and pushes the hide to the kernel', async () => {
    // The registry knows a tag no node carries yet (e.g. an imported .skp
    // layer) and marks it hidden-by-default.
    mockScene.tag_meta_paths = () => ['Imported/HiddenLayer']
    mockScene.tag_meta_hidden = () => new Uint8Array([1])

    await renderAndLoad()
    fireEvent.click(screen.getByRole('button', { name: /^tags$/i }))

    // Before any load reconciles the registry, the session-only hidden set is
    // still empty — the tag renders as visible.
    expect(screen.getByText('HiddenLayer')).toBeInTheDocument()
    expect(screen.queryByTitle('Show tagged objects')).not.toBeInTheDocument()

    // File ▸ New runs applyLoadedBytes, which must re-seed hiddenTagPaths from
    // the (just-loaded) document's tag registry.
    fireEvent.click(screen.getByRole('button', { name: /^file$/i }))
    fireEvent.mouseDown(menubar().getByText('New'))

    await waitFor(() => {
      expect(screen.getByTitle('Show tagged objects')).toBeInTheDocument()
    })
    // The union push reached the kernel, not just the panel UI.
    expect(mockScene.set_hidden).toHaveBeenCalled()
  })

  it('clicking a tag eye toggle calls scene.set_tag_hidden with the path and new hidden state', async () => {
    // A single tagged object is enough — node_tags is called once per node,
    // and there's only one node in the scene, so a fixed return is unambiguous.
    mockScene.object_ids = () => new BigUint64Array([1n])
    mockScene.node_tags = () => ['Walls']

    await renderAndLoad()
    fireEvent.click(screen.getByRole('button', { name: /^tags$/i }))

    fireEvent.click(screen.getByTitle('Hide tagged objects'))
    expect(mockScene.set_tag_hidden).toHaveBeenCalledWith('Walls', true)

    // Toggling again shows it — set_tag_hidden persists the flip back to false.
    fireEvent.click(screen.getByTitle('Show tagged objects'))
    expect(mockScene.set_tag_hidden).toHaveBeenCalledWith('Walls', false)
  })

  it('hiding a tag drops a selected guide on it from the selection', async () => {
    mockScene.object_ids = () => new BigUint64Array([1n])
    mockScene.node_tags = () => ['Walls']
    const mock = mockScene as Record<string, unknown>
    mock.guide_ids = () => new BigUint64Array([7n])
    mock.guide_kind = () => 'point'
    mock.guide_tags = () => []

    await renderAndLoad()
    const latest = () => {
      const calls = vi.mocked(Viewport).mock.calls
      return calls[calls.length - 1][0] as unknown as {
        onSelectGuide: (id: bigint | null) => void
        selectedGuides: bigint[]
      }
    }
    act(() => latest().onSelectGuide(7n))
    expect(Array.from(latest().selectedGuides)).toEqual([7n])

    // What hiding the tag does in the kernel: the guide is no longer listed
    // among the shown guides.
    mock.guide_ids = () => new BigUint64Array()
    fireEvent.click(screen.getByRole('button', { name: /^tags$/i }))
    fireEvent.click(screen.getByTitle('Hide tagged objects'))
    expect(Array.from(latest().selectedGuides)).toEqual([])
  })
})

// ---------------------------------------------------------------------------
// App — user-hidden node registry (manifest v6 per-node persisted hide):
// seed hiddenKeys from the registry on load, and persist the eye toggle
// back to it.
// ---------------------------------------------------------------------------

describe('App — user-hidden node registry', () => {
  // mockScene is a shared singleton across the whole file — restore these
  // overridable methods after each test so other describe blocks (and other
  // tests here) always see the plain defaults.
  const defaultUserHiddenKinds = mockScene.user_hidden_kinds
  const defaultUserHiddenIds = mockScene.user_hidden_ids
  const defaultTopLevelNodes = mockScene.top_level_nodes
  const defaultGroupIds = mockScene.group_ids

  beforeEach(() => {
    vi.clearAllMocks()
    setTrayLayout(DEFAULT_TRAY_LAYOUT)
  })

  afterEach(() => {
    mockScene.user_hidden_kinds = defaultUserHiddenKinds
    mockScene.user_hidden_ids = defaultUserHiddenIds
    mockScene.top_level_nodes = defaultTopLevelNodes
    mockScene.group_ids = defaultGroupIds
  })

  it('seeds hiddenKeys from the registry on File ▸ New and pushes the hide to the kernel', async () => {
    // One top-level group node throughout — before New, the registry hasn't
    // been consulted yet (hiddenKeys starts empty), so it renders visible.
    mockScene.top_level_nodes = () => [{ kind: 'group', id: 7n }]
    mockScene.group_ids = () => new BigUint64Array([7n])

    await renderAndLoad()
    expect(screen.getByTitle('Hide')).toBeInTheDocument()

    // The registry says this group is user-hidden (e.g. a hidden imported
    // .skp component) — File ▸ New re-loads and must re-seed hiddenKeys from
    // the (just-loaded) document's registry.
    mockScene.user_hidden_kinds = () => new Uint8Array([1]) // 1 = group
    mockScene.user_hidden_ids = () => new BigUint64Array([7n])

    fireEvent.click(screen.getByRole('button', { name: /^file$/i }))
    fireEvent.mouseDown(menubar().getByText('New'))

    await waitFor(() => {
      expect(screen.getByTitle('Show')).toBeInTheDocument()
    })
    // The union push reached the kernel, not just the tree UI.
    expect(mockScene.set_hidden).toHaveBeenCalled()
  })

  it('clicking a node eye toggle calls scene.set_node_user_hidden with kind/id/flag', async () => {
    mockScene.top_level_nodes = () => [{ kind: 'group', id: 3n }]
    mockScene.group_ids = () => new BigUint64Array([3n])

    await renderAndLoad()

    fireEvent.click(screen.getByTitle('Hide'))
    expect(mockScene.set_node_user_hidden).toHaveBeenCalledWith(1, 3n, true)

    // Toggling again shows it — set_node_user_hidden persists the flip back.
    fireEvent.click(screen.getByTitle('Show'))
    expect(mockScene.set_node_user_hidden).toHaveBeenCalledWith(1, 3n, false)
  })
})

// ---------------------------------------------------------------------------
// App — import: the .skp import path must seed BOTH the hidden-tag registry
// and the user-hidden-node registry, since imported hidden layers/components
// arrive through the same document registries a load populates.
// ---------------------------------------------------------------------------

describe('App — import seeds hidden tags and hidden node keys', () => {
  const defaultTagMetaPaths = mockScene.tag_meta_paths
  const defaultTagMetaHidden = mockScene.tag_meta_hidden
  const defaultUserHiddenKinds = mockScene.user_hidden_kinds
  const defaultUserHiddenIds = mockScene.user_hidden_ids
  const defaultTopLevelNodes = mockScene.top_level_nodes
  const defaultGroupIds = mockScene.group_ids
  const defaultImportSkp = mockScene.import_skp

  let fakeFileHost: FileHost

  beforeEach(() => {
    vi.clearAllMocks()
    setTrayLayout(DEFAULT_TRAY_LAYOUT)
    fakeFileHost = {
      open: vi.fn(),
      save: vi.fn(),
      saveAs: vi.fn(),
      openForImport: vi.fn().mockResolvedValue({
        kind: 'skp',
        name: 'theater.skp',
        bytes: new Uint8Array(),
      }),
      openAny: vi.fn(),
      exportBinary: vi.fn(),
    }
    vi.mocked(makeFileHost).mockReturnValue(fakeFileHost)
  })

  afterEach(() => {
    mockScene.tag_meta_paths = defaultTagMetaPaths
    mockScene.tag_meta_hidden = defaultTagMetaHidden
    mockScene.user_hidden_kinds = defaultUserHiddenKinds
    mockScene.user_hidden_ids = defaultUserHiddenIds
    mockScene.top_level_nodes = defaultTopLevelNodes
    mockScene.group_ids = defaultGroupIds
    mockScene.import_skp = defaultImportSkp
    vi.mocked(makeFileHost).mockReset()
  })

  it('File ▸ Import… seeds both hiddenTagPaths and hiddenKeys from the post-import registries', async () => {
    // The import populates one hidden tag and one hidden (imported) group —
    // both registries only reflect this *after* scene.import_skp runs.
    mockScene.tag_meta_paths = () => ['Imported/HiddenLayer']
    mockScene.tag_meta_hidden = () => new Uint8Array([1])
    mockScene.user_hidden_kinds = () => new Uint8Array([1]) // 1 = group
    mockScene.user_hidden_ids = () => new BigUint64Array([9n])
    mockScene.top_level_nodes = () => [{ kind: 'group', id: 9n }]
    mockScene.group_ids = () => new BigUint64Array([9n])

    await renderAndLoad()

    // Before Import, the outliner renders the group visible.
    expect(screen.getByTitle('Hide')).toBeInTheDocument()

    fireEvent.click(screen.getByRole('button', { name: /^file$/i }))
    fireEvent.mouseDown(menubar().getByText('Import…'))

    await waitFor(() => {
      expect(mockScene.import_skp).toHaveBeenCalled()
    })

    // Hidden node: the group's eye toggle now reads "Show" (hidden).
    await waitFor(() => {
      expect(screen.getByTitle('Show')).toBeInTheDocument()
    })

    // Hidden tag: the Tags panel shows the imported layer as hidden too.
    fireEvent.click(screen.getByRole('button', { name: /^tags$/i }))
    expect(screen.getByTitle('Show tagged objects')).toBeInTheDocument()

    // Both hides reached the kernel via the same union push.
    expect(mockScene.set_hidden).toHaveBeenCalled()
  })
})

// ---------------------------------------------------------------------------
// App — import overlay lifecycle: the ImportingOverlay (role="status") must
// be committed to the DOM *before* the blocking scene.import_* call runs, and
// must always be cleared afterwards — on success, on throw, and on a picker
// cancel it must never appear at all.  (Whether the browser actually paints
// the committed overlay before the freeze is the double-rAF nextPaint()
// barrier's job — see paint.test.ts; here we assert the state sequencing.)
// ---------------------------------------------------------------------------

describe('App — import overlay lifecycle', () => {
  const defaultImportSkp = mockScene.import_skp
  const emptyReport = {
    objects_created: 0,
    lines_added: 0,
    watertight: 0,
    leaky: 0,
    health: { objects: 0, solids: 0, flat_sheets: 0, bent_sheets: 0, cappable: 0, holes: 0, mixed: 0, non_manifold: 0, seam_families: 0 },
    skipped: [] as { name: string; reason: string }[],
    textures_missing: [] as string[],
    warnings: [] as string[],
  }

  let fakeFileHost: FileHost

  beforeEach(() => {
    vi.clearAllMocks()
    setTrayLayout(DEFAULT_TRAY_LAYOUT)
    fakeFileHost = {
      open: vi.fn(),
      save: vi.fn(),
      saveAs: vi.fn(),
      openForImport: vi.fn().mockResolvedValue({
        kind: 'skp',
        name: 'guest-house.skp',
        bytes: new Uint8Array(),
      }),
      openAny: vi.fn(),
      exportBinary: vi.fn(),
    }
    vi.mocked(makeFileHost).mockReturnValue(fakeFileHost)
  })

  afterEach(() => {
    mockScene.import_skp = defaultImportSkp
    vi.mocked(makeFileHost).mockReset()
  })

  const triggerImport = () => {
    fireEvent.click(screen.getByRole('button', { name: /^file$/i }))
    fireEvent.mouseDown(menubar().getByText('Import…'))
  }

  it('shows the overlay before scene.import_skp runs and clears it after success', async () => {
    // Snapshot overlay visibility at the exact moment the blocking import
    // starts — the overlay must already be in the DOM by then.
    let overlayVisibleAtImport = false
    mockScene.import_skp = vi.fn(() => {
      overlayVisibleAtImport = screen.queryByRole('status') !== null
      return emptyReport
    })

    await renderAndLoad()
    triggerImport()

    await waitFor(() => expect(mockScene.import_skp).toHaveBeenCalled())
    expect(overlayVisibleAtImport).toBe(true)

    // finally-clause: the overlay clears once the import completes.
    await waitFor(() => expect(screen.queryByRole('status')).not.toBeInTheDocument())
  })

  it('arms the autosave tick for the imported document (its recovery copy is written)', async () => {
    mockScene.import_skp = vi.fn(() => emptyReport)
    await renderAndLoad()
    const timers = vi.spyOn(globalThis, 'setTimeout')
    try {
      triggerImport()
      await waitFor(() => expect(mockScene.import_skp).toHaveBeenCalled())
      await waitFor(() => expect(screen.queryByRole('status')).not.toBeInTheDocument())
      // The reset runs with dirty-marking suppressed, so only the import's own
      // commit arms the tick; without it the imported document is dirty with no
      // recovery copy until the person's next edit.
      expect(timers.mock.calls.some(([, ms]) => ms === AUTOSAVE_INTERVAL_MS)).toBe(true)
    } finally {
      timers.mockRestore()
    }
  })

  it('clears the overlay when the import throws, and surfaces a toast', async () => {
    mockScene.import_skp = vi.fn(() => {
      throw new Error('corrupt chunk')
    })

    await renderAndLoad()
    triggerImport()

    await waitFor(() => expect(mockScene.import_skp).toHaveBeenCalled())
    await waitFor(() => expect(screen.queryByRole('status')).not.toBeInTheDocument())
    expect(screen.getByText(/Import failed: corrupt chunk/)).toBeInTheDocument()
  })

  it('keeps the import error on screen until it is clicked away', async () => {
    mockScene.import_skp = vi.fn(() => {
      throw new Error('malformed sections')
    })

    await renderAndLoad()
    triggerImport()
    await screen.findByText(/Import failed: malformed sections/)
    // Well past the ordinary 4 s toast lifetime, it is still there.
    await new Promise((r) => setTimeout(r, 4600))
    const toast = screen.getByText(/Import failed: malformed sections/).closest('[data-testid="toast"]') as HTMLElement
    expect(toast).not.toBeNull()
    expect(within(toast).getByText(/click to dismiss/i)).toBeInTheDocument()
    fireEvent.click(toast)
    expect(screen.queryByText(/Import failed: malformed sections/)).not.toBeInTheDocument()
  }, 15000)

  it('latches the kernel-panic banner when the import traps the wasm kernel', async () => {
    // A wasm trap mid-import (an out-of-memory abort on a model too big for
    // the browser kernel) surfaces as the engine's "unreachable" error and
    // leaves the Scene borrow-locked: the toast still shows, and the sticky
    // banner (latched by handleToast's panic-text check) says the session
    // is unusable. Pins the import path against a toast that stops latching.
    mockScene.import_skp = vi.fn(() => {
      throw new Error('Unreachable code should not be executed')
    })

    await renderAndLoad()
    triggerImport()

    await waitFor(() => expect(mockScene.import_skp).toHaveBeenCalled())
    expect(await screen.findByText(/Import failed: .*unreachable/i)).toBeInTheDocument()
    expect(screen.getByText(/kernel error occurred/i)).toBeInTheDocument()
  })

  it('never shows the overlay when the user cancels the file picker', async () => {
    vi.mocked(fakeFileHost.openForImport).mockResolvedValue(null)

    await renderAndLoad()
    triggerImport()

    await waitFor(() => expect(fakeFileHost.openForImport).toHaveBeenCalled())
    expect(mockScene.import_skp).not.toHaveBeenCalled()
    expect(screen.queryByRole('status')).not.toBeInTheDocument()
  })
})

// ---------------------------------------------------------------------------
// App — STL import: the units-chooser modal (DESIGN §5) must appear
// BEFORE the blocking overlay, and its resolved unit_scale must be exactly
// what reaches scene.import_stl. Cancelling the chooser must behave like
// cancelling the file picker (no import, no overlay, document untouched).
// ---------------------------------------------------------------------------

describe('App — STL import units chooser', () => {
  const defaultImportStl = mockScene.import_stl
  const emptyReport = {
    objects_created: 1,
    lines_added: 0,
    watertight: 1,
    leaky: 0,
    health: { objects: 0, solids: 0, flat_sheets: 0, bent_sheets: 0, cappable: 0, holes: 0, mixed: 0, non_manifold: 0, seam_families: 0 },
    skipped: [] as { name: string; reason: string }[],
    textures_missing: [] as string[],
    warnings: [] as string[],
  }

  let fakeFileHost: FileHost

  beforeEach(() => {
    vi.clearAllMocks()
    setTrayLayout(DEFAULT_TRAY_LAYOUT)
    // The last-STL-unit singleton persists across tests; reset so the chooser
    // defaults to Millimeters regardless of what a prior test picked.
    resetStlImportUnitForTest()
    fakeFileHost = {
      open: vi.fn(),
      save: vi.fn(),
      saveAs: vi.fn(),
      openForImport: vi.fn().mockResolvedValue({
        kind: 'stl',
        name: 'bracket.stl',
        bytes: new Uint8Array([1, 2, 3]),
      }),
      openAny: vi.fn(),
      exportBinary: vi.fn(),
    }
    vi.mocked(makeFileHost).mockReturnValue(fakeFileHost)
  })

  afterEach(() => {
    mockScene.import_stl = defaultImportStl
    vi.mocked(makeFileHost).mockReset()
  })

  const triggerImport = () => {
    fireEvent.click(screen.getByRole('button', { name: /^file$/i }))
    fireEvent.mouseDown(menubar().getByText('Import…'))
  }

  it('shows the units chooser before the overlay, defaulting to Millimeters', async () => {
    mockScene.import_stl = vi.fn(() => emptyReport)

    await renderAndLoad()
    triggerImport()

    const dialog = await screen.findByRole('dialog', { name: /stl import units/i })
    expect(within(dialog).getByRole('radio', { name: /millimeters/i })).toBeChecked()
    // The blocking overlay must not appear until AFTER the unit is chosen.
    expect(screen.queryByRole('status')).not.toBeInTheDocument()
    expect(mockScene.import_stl).not.toHaveBeenCalled()
  })

  it('threads the default Millimeters choice through to scene.import_stl as unit_scale 0.001', async () => {
    mockScene.import_stl = vi.fn(() => emptyReport)

    await renderAndLoad()
    triggerImport()

    const dialog = await screen.findByRole('dialog', { name: /stl import units/i })
    fireEvent.click(within(dialog).getByRole('button', { name: /^import$/i }))

    await waitFor(() => expect(mockScene.import_stl).toHaveBeenCalled())
    expect(mockScene.import_stl).toHaveBeenCalledWith(new Uint8Array([1, 2, 3]), 0.001, 'bracket')
  })

  it('threads a non-default choice (Inches) through as unit_scale 0.0254', async () => {
    mockScene.import_stl = vi.fn(() => emptyReport)

    await renderAndLoad()
    triggerImport()

    const dialog = await screen.findByRole('dialog', { name: /stl import units/i })
    fireEvent.click(within(dialog).getByRole('radio', { name: /inches/i }))
    fireEvent.click(within(dialog).getByRole('button', { name: /^import$/i }))

    await waitFor(() => expect(mockScene.import_stl).toHaveBeenCalled())
    expect(mockScene.import_stl).toHaveBeenCalledWith(new Uint8Array([1, 2, 3]), 0.0254, 'bracket')
  })

  it('cancelling the units chooser never imports and leaves the document untouched', async () => {
    mockScene.import_stl = vi.fn(() => emptyReport)

    await renderAndLoad()
    triggerImport()

    const dialog = await screen.findByRole('dialog', { name: /stl import units/i })
    fireEvent.click(within(dialog).getByRole('button', { name: /cancel/i }))

    await waitFor(() =>
      expect(screen.queryByRole('dialog', { name: /stl import units/i })).not.toBeInTheDocument(),
    )
    expect(mockScene.import_stl).not.toHaveBeenCalled()
    expect(screen.queryByRole('status')).not.toBeInTheDocument()
  })

  it('a second import triggered while the units chooser is open is refused (no hang, first import survives)', async () => {
    mockScene.import_stl = vi.fn(() => emptyReport)

    await renderAndLoad()
    triggerImport()

    // First chooser is open.
    const dialog = await screen.findByRole('dialog', { name: /stl import units/i })
    expect(vi.mocked(fakeFileHost.openForImport)).toHaveBeenCalledTimes(1)

    // Fire a SECOND import while the first chooser is still open. The
    // re-entrancy guard must refuse it: no second file dialog, and the first
    // chooser stays exactly as it was (not clobbered).
    triggerImport()
    await Promise.resolve()
    expect(vi.mocked(fakeFileHost.openForImport)).toHaveBeenCalledTimes(1)
    expect(screen.getByRole('dialog', { name: /stl import units/i })).toBe(dialog)

    // Completing the FIRST chooser still drives its import to completion —
    // proof the first call was never orphaned.
    fireEvent.click(within(dialog).getByRole('button', { name: /^import$/i }))
    await waitFor(() => expect(mockScene.import_stl).toHaveBeenCalledTimes(1))
    expect(mockScene.import_stl).toHaveBeenCalledWith(new Uint8Array([1, 2, 3]), 0.001, 'bracket')
  })
})

// ---------------------------------------------------------------------------
// App — the unified Open dialog (File ▸ Open… / Welcome's "Open a file…"):
// ONE dialog (`FileHost.openAny()`) covering `.hew` plus every import format,
// dispatching by the picked extension. Exercises the actual openDocument()
// dispatch — not just openForImport()'s pre-existing File ▸ Import… path
// the tests above cover — including the fix for a stale docSession after a
// failed import (see runImportPick's catch block in App.tsx).
// ---------------------------------------------------------------------------
describe('App — unified Open dialog', () => {
  const defaultImportStl = mockScene.import_stl
  const defaultLoad = mockScene.load
  const emptyReport = {
    objects_created: 1,
    lines_added: 0,
    watertight: 1,
    leaky: 0,
    health: { objects: 0, solids: 0, flat_sheets: 0, bent_sheets: 0, cappable: 0, holes: 0, mixed: 0, non_manifold: 0, seam_families: 0 },
    skipped: [] as { name: string; reason: string }[],
    textures_missing: [] as string[],
    warnings: [] as string[],
  }

  let fakeFileHost: FileHost

  beforeEach(() => {
    vi.clearAllMocks()
    setTrayLayout(DEFAULT_TRAY_LAYOUT)
    resetStlImportUnitForTest()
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
    mockScene.import_stl = defaultImportStl
    mockScene.load = defaultLoad
    vi.mocked(makeFileHost).mockReset()
    // The kernel-stop tests below leave module state behind if an
    // assertion fails partway; clear it here so one failure stays one.
    delete (globalThis as { __hewLastPanic?: unknown }).__hewLastPanic
    clearKernelStop()
    vi.mocked(kernelMemoryBytes).mockReturnValue(null)
  })

  const triggerOpen = () => {
    fireEvent.click(screen.getByRole('button', { name: /^file$/i }))
    fireEvent.mouseDown(menubar().getByText('Open…'))
  }
  const triggerImport = () => {
    fireEvent.click(screen.getByRole('button', { name: /^file$/i }))
    fireEvent.mouseDown(menubar().getByText('Import…'))
  }

  it('a picked .hew file loads straight through — no STL units chooser, no import report', async () => {
    vi.mocked(fakeFileHost.openAny).mockResolvedValue({
      kind: 'hew',
      name: 'my-house.hew',
      bytes: new Uint8Array([7, 7, 7]),
      handle: '/tmp/my-house.hew',
    })

    await renderAndLoad()
    triggerOpen()

    await waitFor(() => expect(mockScene.load).toHaveBeenCalledWith(new Uint8Array([7, 7, 7])))
    // The document name now reflects the opened file (proof the hew branch,
    // not the import branch, ran) — and neither import-only surface appeared.
    expect(await screen.findByText('my-house.hew')).toBeInTheDocument()
    expect(screen.queryByRole('dialog', { name: /stl import units/i })).not.toBeInTheDocument()
    expect(screen.queryByRole('dialog', { name: /import report/i })).not.toBeInTheDocument()
    expect(mockScene.import_stl).not.toHaveBeenCalled()
  })

  it('warns about newer data the first time a document change leaves it touched', async () => {
    let touched = 0
    const mock = mockScene as Record<string, unknown>
    mock.newer_data_json = () => JSON.stringify({
      features: [{ name: 'future-a', since: '1.6.0', rule: 'tied', approx: false, owners: 1 }],
      leftovers: [],
      touched,
      readonlyOwners: 0,
    })
    vi.mocked(fakeFileHost.openAny).mockResolvedValue({
      kind: 'hew',
      name: 'future.hew',
      bytes: new Uint8Array([1]),
      handle: null,
    })
    await renderAndLoad()
    triggerOpen()
    await waitFor(() => expect(mockScene.load).toHaveBeenCalled())
    const changed = () => {
      const calls = vi.mocked(Viewport).mock.calls
      return (calls[calls.length - 1][0] as unknown as { onDocumentChanged: () => void }).onDocumentChanged
    }
    // A change that leaves nothing touched says nothing.
    act(() => changed()())
    expect(screen.queryByText(/can’t update/)).not.toBeInTheDocument()
    // A guide commit (the Move tool's landed guide) reaches the same hook.
    touched = 1
    act(() => changed()())
    expect(await screen.findByText(/can’t update/)).toBeInTheDocument()
    delete mock.newer_data_json
  })

  describe('open notice (what Hew changed while opening)', () => {
    const NOTICE = /nested inside themselves, so Hew moved them to the top level/
    const setNotes = (n: { groups_untangled: number; items_in_two_groups: number }) => {
      ;(mockScene as Record<string, unknown>).load_notes_json = () => JSON.stringify(n)
    }
    const openFile = async (name: string) => {
      vi.mocked(fakeFileHost.openAny).mockResolvedValue({ kind: 'hew', name, bytes: new Uint8Array([1]), handle: null })
      triggerOpen()
      await waitFor(() => expect(screen.getByText(name)).toBeInTheDocument())
    }
    afterEach(() => {
      delete (mockScene as Record<string, unknown>).load_notes_json
    })

    it('shows the notice once after Open, keeps it through re-renders, and Dismiss removes it', async () => {
      setNotes({ groups_untangled: 3, items_in_two_groups: 0 })
      await renderAndLoad()
      await openFile('tangled.hew')
      expect(await screen.findAllByText(NOTICE)).toHaveLength(1)
      expect(screen.getByRole('status', { name: /./ })).toBeInTheDocument()
      // A re-render (a viewport change reaches App) neither duplicates nor drops it.
      const calls = vi.mocked(Viewport).mock.calls
      act(() => (calls[calls.length - 1][0] as unknown as { onDocumentChanged: () => void }).onDocumentChanged())
      expect(screen.getAllByText(NOTICE)).toHaveLength(1)
      fireEvent.click(screen.getByTestId('open-notice-dismiss'))
      expect(screen.queryByText(NOTICE)).not.toBeInTheDocument()
      // A change after dismissing does not bring it back.
      act(() => (calls[calls.length - 1][0] as unknown as { onDocumentChanged: () => void }).onDocumentChanged())
      expect(screen.queryByText(NOTICE)).not.toBeInTheDocument()
    })

    it('a clean open shows nothing, and the next open of a tangled file shows it again, once', async () => {
      setNotes({ groups_untangled: 0, items_in_two_groups: 0 })
      await renderAndLoad()
      await openFile('clean.hew')
      expect(screen.queryByTestId('open-notice-bar')).not.toBeInTheDocument()
      setNotes({ groups_untangled: 3, items_in_two_groups: 0 })
      await openFile('tangled-again.hew')
      expect(await screen.findAllByText(NOTICE)).toHaveLength(1)
      // Opening a clean file replaces the notice (it belongs to the file it came from).
      setNotes({ groups_untangled: 0, items_in_two_groups: 0 })
      await openFile('clean-again.hew')
      expect(screen.queryByText(NOTICE)).not.toBeInTheDocument()
    })

    it('a file with newer-build data AND a load notice shows both bars, newer first, each dismissible alone', async () => {
      setNotes({ groups_untangled: 3, items_in_two_groups: 0 })
      ;(mockScene as Record<string, unknown>).newer_data_json = () =>
        JSON.stringify({
          features: [{ name: 'future-a', since: '1.6.0', rule: 'keep', approx: false, owners: 1 }],
          leftovers: [],
          touched: 0,
          readonlyOwners: 0,
        })
      try {
        await renderAndLoad()
        await openFile('both-bars.hew')
        const newer = await screen.findByTestId('newer-data-bar')
        const notice = await screen.findByTestId('open-notice-bar')
        expect(newer.compareDocumentPosition(notice) & Node.DOCUMENT_POSITION_FOLLOWING).toBeTruthy()
        // They cannot overlap: both sit in the one notice column, which
        // stacks them, and neither positions itself. (jsdom has no layout;
        // FileNoticeColumn.test.tsx checks the column itself.)
        const column = screen.getByTestId('file-notice-column')
        expect(newer.parentElement).toBe(column)
        expect(notice.parentElement).toBe(column)
        for (const bar of [newer, notice]) {
          expect(bar.style.position).toBe('')
          expect(bar.style.bottom).toBe('')
        }
        // Dismissing one leaves the other.
        fireEvent.click(screen.getByTestId('newer-data-dismiss'))
        expect(screen.queryByTestId('newer-data-bar')).not.toBeInTheDocument()
        expect(screen.getByTestId('open-notice-bar')).toBeInTheDocument()
        fireEvent.click(screen.getByTestId('open-notice-dismiss'))
        expect(screen.queryByTestId('open-notice-bar')).not.toBeInTheDocument()
      } finally {
        delete (mockScene as Record<string, unknown>).newer_data_json
      }
    })

    it('both counts: both sentences, untangle first', async () => {
      setNotes({ groups_untangled: 3, items_in_two_groups: 4 })
      await renderAndLoad()
      await openFile('both.hew')
      const text = (await screen.findByTestId('open-notice-bar')).textContent ?? ''
      expect(text.indexOf('nested inside themselves')).toBeGreaterThanOrEqual(0)
      expect(text.indexOf('listed more than once in the file’s groups')).toBeGreaterThan(text.indexOf('nested inside themselves'))
    })
  })

  it('a .hew that fails to load is kept for a bug report, and the next open that lands drops it', async () => {
    clearOpenAttempt()
    mockScene.load = vi.fn(() => {
      throw new Error('LoadError: bad manifest')
    })
    vi.mocked(fakeFileHost.openAny).mockResolvedValue({
      kind: 'hew',
      name: 'broken.hew',
      bytes: new Uint8Array([9, 9]),
      handle: null,
    })

    await renderAndLoad()
    triggerOpen()

    await waitFor(() => expect(getFailedOpen()).not.toBeNull())
    const held = getFailedOpen()!
    expect(held.name).toBe('broken.hew')
    expect(held.label).toBe('Hew document (.hew)')
    expect(held.bytes).toEqual(new Uint8Array([9, 9]))
    expect(held.error).toMatch(/bad manifest/)

    mockScene.load = defaultLoad
    vi.mocked(fakeFileHost.openAny).mockResolvedValue({
      kind: 'hew',
      name: 'good.hew',
      bytes: new Uint8Array([7]),
      handle: null,
    })
    triggerOpen()
    await waitFor(() => expect(screen.getByText('good.hew')).toBeInTheDocument())
    expect(getFailedOpen()).toBeNull()
  })

  it('an open that runs the kernel out of memory names the cause and hands the page to the crash screen', async () => {
    clearOpenAttempt()
    clearKernelStop()
    delete (globalThis as { __hewLastPanic?: unknown }).__hewLastPanic
    // Rust's out-of-memory abort is a bare wasm trap with memory at the
    // 4 GiB wasm32 ceiling: no panic hook runs, so the page is what names it.
    vi.mocked(kernelMemoryBytes).mockReturnValue(4095.9 * 1024 * 1024)
    mockScene.load = vi.fn(() => {
      throw new WebAssembly.RuntimeError('unreachable')
    })
    vi.mocked(fakeFileHost.openAny).mockResolvedValue({
      kind: 'hew',
      name: 'Big.hew',
      bytes: new Uint8Array(1024),
      handle: null,
    })
    const panicEvent = vi.fn()
    window.addEventListener(KERNEL_PANIC_EVENT, panicEvent)

    try {
      await renderAndLoad()
      triggerOpen()
      await waitFor(() => expect(panicEvent).toHaveBeenCalledTimes(1))
    } finally {
      window.removeEventListener(KERNEL_PANIC_EVENT, panicEvent)
      vi.mocked(kernelMemoryBytes).mockReturnValue(null)
    }

    // The file is kept for the report, with the cause as its error.
    const held = getFailedOpen()!
    expect(held.name).toBe('Big.hew')
    expect(held.error).toMatch(/ran out of memory opening it; kernel memory 4095\.9 MB/)
    // The crash screen gets the explanation; the capture reads like the hook's.
    expect(getKernelStop()?.headline).toBe('This model is too large for Hew to open')
    expect(getKernelStop()?.detail).toMatch(/opening Big\.hew \(1\.0 KB\)/)
    // The command-line route converts a .skp; a .hew has nothing to convert.
    expect(getKernelStop()?.route).toBeUndefined()
    expect(getPanicCapture()?.message).toBe('Out of memory opening Big.hew (1.0 KB); kernel memory 4095.9 MB')
    expect(getPanicCapture()?.recording).toBeNull()
    delete (globalThis as { __hewLastPanic?: unknown }).__hewLastPanic
    clearKernelStop()
  })

  it('an out-of-memory open of a .skp names the hew-cli route, with a command to run', async () => {
    clearOpenAttempt()
    clearKernelStop()
    delete (globalThis as { __hewLastPanic?: unknown }).__hewLastPanic
    vi.mocked(kernelMemoryBytes).mockReturnValue(4095.9 * 1024 * 1024)
    const scene = mockScene as unknown as Record<string, unknown>
    scene.open_skp_begin = vi.fn(() => {
      throw new WebAssembly.RuntimeError('unreachable')
    })
    vi.mocked(fakeFileHost.openAny).mockResolvedValue({
      kind: 'skp',
      name: 'Theater.SKP',
      bytes: new Uint8Array(1024),
      handle: null,
    })
    const panicEvent = vi.fn()
    window.addEventListener(KERNEL_PANIC_EVENT, panicEvent)

    try {
      await renderAndLoad()
      triggerOpen()
      await waitFor(() => expect(panicEvent).toHaveBeenCalledTimes(1))
    } finally {
      window.removeEventListener(KERNEL_PANIC_EVENT, panicEvent)
      vi.mocked(kernelMemoryBytes).mockReturnValue(null)
      delete scene.open_skp_begin
    }

    // The web build shows this too, so the copy says where hew-cli comes from.
    const route = getKernelStop()?.route
    expect(route?.text).toMatch(/hew-cli, a command-line program that comes with the Hew desktop app/)
    expect(route?.text).toContain('https://github.com/hew3d/hew/blob/main/docs/API_GUIDE.md#install-hew-cli')
    expect(route?.command).toBe(`hew-cli dispatch hew.doc.save '{"path":"Theater.hew"}' --file 'Theater.SKP'`)
    // The command names the file, so nothing asks the user to edit it.
    expect(route?.text).not.toMatch(/model/)
    delete (globalThis as { __hewLastPanic?: unknown }).__hewLastPanic
    clearKernelStop()
  })

  it('an open that traps with memory to spare is a stop, not an out-of-memory', async () => {
    clearOpenAttempt()
    clearKernelStop()
    delete (globalThis as { __hewLastPanic?: unknown }).__hewLastPanic
    vi.mocked(kernelMemoryBytes).mockReturnValue(512 * 1024 * 1024)
    mockScene.load = vi.fn(() => {
      throw new WebAssembly.RuntimeError('memory access out of bounds')
    })
    vi.mocked(fakeFileHost.openAny).mockResolvedValue({
      kind: 'hew',
      name: 'Odd.hew',
      bytes: new Uint8Array(16),
      handle: null,
    })
    const panicEvent = vi.fn()
    window.addEventListener(KERNEL_PANIC_EVENT, panicEvent)

    try {
      await renderAndLoad()
      triggerOpen()
      await waitFor(() => expect(panicEvent).toHaveBeenCalledTimes(1))
    } finally {
      window.removeEventListener(KERNEL_PANIC_EVENT, panicEvent)
      vi.mocked(kernelMemoryBytes).mockReturnValue(null)
    }

    expect(getFailedOpen()!.error).toMatch(/Hew stopped while opening it \(memory access out of bounds; kernel memory 512\.0 MB\)/)
    expect(getKernelStop()?.headline).toBe('Hew stopped while opening the file')
    expect(getPanicCapture()?.message).toMatch(/^Kernel trap opening Odd\.hew \(16 B\): memory access out of bounds/)
    delete (globalThis as { __hewLastPanic?: unknown }).__hewLastPanic
    clearKernelStop()
  })

  it('a trap after a real panic keeps the panic as the cause, not the memory', async () => {
    clearOpenAttempt()
    // The Rust panic hook runs before the trap reaches the catch: by then
    // the capture (with the real message) exists and the crash screen is up.
    ;(globalThis as { __hewLastPanic?: unknown }).__hewLastPanic = {
      at: '2026-01-01T00:00:00.000Z',
      message: 'panicked at crates/kernel/src/document.rs:42: capacity overflow',
      recording: '{"version":2,"calls":[],"golden_hash":0}',
    }
    vi.mocked(kernelMemoryBytes).mockReturnValue(4095.9 * 1024 * 1024)
    mockScene.load = vi.fn(() => {
      throw new WebAssembly.RuntimeError('unreachable')
    })
    vi.mocked(fakeFileHost.openAny).mockResolvedValue({
      kind: 'hew',
      name: 'Big.hew',
      bytes: new Uint8Array(1024),
      handle: null,
    })
    const panicEvent = vi.fn()
    window.addEventListener(KERNEL_PANIC_EVENT, panicEvent)
    try {
      await renderAndLoad()
      triggerOpen()
      await waitFor(() => expect(getFailedOpen()?.error).not.toBeNull())
    } finally {
      window.removeEventListener(KERNEL_PANIC_EVENT, panicEvent)
    }

    expect(getFailedOpen()!.error).toMatch(/internal error opening it \(panicked at .*capacity overflow; kernel memory 4095\.9 MB\)/)
    expect(getKernelStop()).toBeNull()
    expect(panicEvent).not.toHaveBeenCalled()
    // The hook's capture, recording included, is left alone.
    expect(getPanicCapture()?.recording).toBe('{"version":2,"calls":[],"golden_hash":0}')
  })

  it('a typed refusal leaves the kernel running: no stop, no panic event', async () => {
    clearOpenAttempt()
    mockScene.load = vi.fn(() => {
      throw new Error('LoadError: bad manifest')
    })
    vi.mocked(fakeFileHost.openAny).mockResolvedValue({
      kind: 'hew',
      name: 'broken.hew',
      bytes: new Uint8Array([9, 9]),
      handle: null,
    })
    const panicEvent = vi.fn()
    window.addEventListener(KERNEL_PANIC_EVENT, panicEvent)
    try {
      await renderAndLoad()
      triggerOpen()
      await waitFor(() => expect(getFailedOpen()).not.toBeNull())
    } finally {
      window.removeEventListener(KERNEL_PANIC_EVENT, panicEvent)
    }
    expect(panicEvent).not.toHaveBeenCalled()
    expect(getKernelStop()).toBeNull()
    expect(getPanicCapture()).toBeNull()
  })

  it('records a successful .hew open into the web recents store (io/recents.ts)', async () => {
    vi.mocked(fakeFileHost.openAny).mockResolvedValue({
      kind: 'hew',
      name: 'my-house.hew',
      bytes: new Uint8Array([7, 7, 7]),
      handle: null, // web build: no filesystem path/handle
    })

    await renderAndLoad()
    triggerOpen()

    await waitFor(() => expect(mockScene.load).toHaveBeenCalledWith(new Uint8Array([7, 7, 7])))
    expect(vi.mocked(recordRecent)).toHaveBeenCalledWith(new Uint8Array([7, 7, 7]), 'my-house.hew')
  })

  it('a picked .stl file routes through the same units chooser as File ▸ Import…', async () => {
    mockScene.import_stl = vi.fn(() => emptyReport)
    vi.mocked(fakeFileHost.openAny).mockResolvedValue({
      kind: 'stl',
      name: 'bracket.stl',
      bytes: new Uint8Array([1, 2, 3]),
    })

    await renderAndLoad()
    triggerOpen()

    const dialog = await screen.findByRole('dialog', { name: /stl import units/i })
    fireEvent.click(within(dialog).getByRole('button', { name: /^import$/i }))

    await waitFor(() => expect(mockScene.import_stl).toHaveBeenCalled())
    expect(mockScene.import_stl).toHaveBeenCalledWith(new Uint8Array([1, 2, 3]), 0.001, 'bracket')
    expect(await screen.findByRole('dialog', { name: /import report/i })).toBeInTheDocument()
  })

  it('the re-entrancy guard is shared: File ▸ Open… while File ▸ Import…\'s chooser is open is refused', async () => {
    mockScene.import_stl = vi.fn(() => emptyReport)
    vi.mocked(fakeFileHost.openForImport).mockResolvedValue({
      kind: 'stl',
      name: 'bracket.stl',
      bytes: new Uint8Array([1, 2, 3]),
    })

    await renderAndLoad()
    triggerImport()

    const dialog = await screen.findByRole('dialog', { name: /stl import units/i })
    expect(vi.mocked(fakeFileHost.openForImport)).toHaveBeenCalledTimes(1)

    // Fire the UNIFIED Open path (a different entry point) while the first
    // gesture's chooser is still open — the shared guard must refuse it too.
    triggerOpen()
    await Promise.resolve()
    expect(vi.mocked(fakeFileHost.openAny)).not.toHaveBeenCalled()
    expect(screen.getByRole('dialog', { name: /stl import units/i })).toBe(dialog)

    // The first (Import) gesture still completes normally — proof it wasn't
    // orphaned by the refused cross-entry-point second call.
    fireEvent.click(within(dialog).getByRole('button', { name: /^import$/i }))
    await waitFor(() => expect(mockScene.import_stl).toHaveBeenCalledTimes(1))
  })

  it('a failed import through the unified Open dialog keeps the earlier document and its file — nothing was replaced', async () => {
    // First, a real .hew is open (so currentRef/name point at a real file).
    vi.mocked(fakeFileHost.openAny).mockResolvedValueOnce({
      kind: 'hew',
      name: 'my-house.hew',
      bytes: new Uint8Array([7, 7, 7]),
      handle: '/tmp/my-house.hew',
    })
    await renderAndLoad()
    triggerOpen()
    expect(await screen.findByText('my-house.hew')).toBeInTheDocument()
    const loads = mockScene.load.mock.calls.length

    // Now the same unified dialog picks a corrupt STL — the import throws.
    mockScene.import_stl = vi.fn(() => {
      throw new Error('bad data')
    })
    vi.mocked(fakeFileHost.openAny).mockResolvedValueOnce({
      kind: 'stl',
      name: 'corrupt.stl',
      bytes: new Uint8Array([9, 9, 9]),
    })
    triggerOpen()

    const chooser = await screen.findByRole('dialog', { name: /stl import units/i })
    fireEvent.click(within(chooser).getByRole('button', { name: /^import$/i }))

    // The failure toasts, and the document is as it was: the kernel built the
    // import on the side, so nothing was loaded over it and the session still
    // names the file the live scene still holds.
    await waitFor(() => expect(screen.getByText(/import failed/i)).toBeInTheDocument())
    expect(screen.getByText('my-house.hew')).toBeInTheDocument()
    expect(screen.queryByText('Untitled')).not.toBeInTheDocument()
    expect(mockScene.load).toHaveBeenCalledTimes(loads)
  })

  it('a further File ▸ Open onto an already-open, DIRTY document confirms discarding first (web build — no Tauri window support to fall back to)', async () => {
    // Open the first document — the window is no longer pristine afterward
    // (isPristineDocument requires currentRef === null).
    vi.mocked(fakeFileHost.openAny).mockResolvedValueOnce({
      kind: 'hew',
      name: 'my-house.hew',
      bytes: new Uint8Array([7, 7, 7]),
      handle: '/tmp/my-house.hew',
    })
    await renderAndLoad()
    triggerOpen()
    expect(await screen.findByText('my-house.hew')).toBeInTheDocument()

    // Dirty it via the semantic harness (a real mutation, not a flag flip) —
    // confirmDiscard is a no-op-true while clean, so this is what makes the
    // discard prompt actually fire below. addNodeTag is a convenient
    // lightweight mutation (mockScene.add_node_tag is already a no-op spy).
    const harness = (window as unknown as {
      __hew_test: { addNodeTag: (kind: string, id: string, path: string[]) => void }
    }).__hew_test
    act(() => harness.addNodeTag('object', '1', ['tag']))

    vi.mocked(fakeFileHost.openAny).mockResolvedValueOnce({
      kind: 'hew',
      name: 'other.hew',
      bytes: new Uint8Array([1, 1, 1]),
      handle: '/tmp/other.hew',
    })

    // Cancelling the in-app UnsavedChangesDialog (Lane C) leaves the open
    // document completely untouched — the pick's own openAny() is never
    // even reached (confirmDiscard runs before it, on the web fallback
    // path), so it's still just the one call from opening my-house.hew.
    triggerOpen()
    const cancelDialog = await screen.findByRole('dialog', { name: /unsaved changes/i })
    fireEvent.click(within(cancelDialog).getByRole('button', { name: /^cancel$/i }))
    await waitFor(() => expect(screen.queryByRole('dialog', { name: /unsaved changes/i })).not.toBeInTheDocument())
    expect(vi.mocked(fakeFileHost.openAny)).toHaveBeenCalledTimes(1)
    expect(screen.getByText('my-house.hew')).toBeInTheDocument()
    expect(mockScene.load).toHaveBeenCalledTimes(1)

    // Don't Save discards it and replaces the document in place — the web
    // build has no Tauri window to open the pick into instead.
    triggerOpen()
    const discardDialog = await screen.findByRole('dialog', { name: /unsaved changes/i })
    fireEvent.click(within(discardDialog).getByRole('button', { name: /don.t save/i }))
    await waitFor(() => expect(mockScene.load).toHaveBeenCalledTimes(2))
    expect(await screen.findByText('other.hew')).toBeInTheDocument()
  })

  describe('File ▸ Revert to Saved', () => {
    const savedBytes = new Uint8Array([4, 5, 6])
    // A web file handle the way the picker hands one back.
    const savedHandle = { getFile: vi.fn(async () => new File([savedBytes], 'my-house.hew')) }
    const clickRevert = () => {
      // A click on a disabled item leaves the menu open: open it only once.
      if (menubar().queryByText('Revert to Saved') === null) {
        fireEvent.click(screen.getByRole('button', { name: /^file$/i }))
      }
      fireEvent.mouseDown(menubar().getByText('Revert to Saved'))
    }
    const dirtyIt = () =>
      act(() => {
        ;(window as unknown as { __hew_test: { addNodeTag: (k: string, i: string, p: string[]) => void } })
          .__hew_test.addNodeTag('object', '1', ['tag'])
      })
    const openSaved = async () => {
      vi.mocked(fakeFileHost.openAny).mockResolvedValueOnce({
        kind: 'hew',
        name: 'my-house.hew',
        bytes: new Uint8Array([7, 7, 7]),
        handle: savedHandle,
      })
      await renderAndLoad()
      triggerOpen()
      expect(await screen.findByText('my-house.hew')).toBeInTheDocument()
    }

    it('does nothing while the document is clean, then asks once with Cancel as the default', async () => {
      await openSaved()
      clickRevert()
      expect(screen.queryByRole('dialog', { name: /revert to saved/i })).not.toBeInTheDocument()

      dirtyIt()
      clickRevert()
      const dialog = await screen.findByRole('dialog', { name: /revert to saved/i })
      expect(within(dialog).getByText('This throws away everything you changed since the last save.')).toBeInTheDocument()
      expect(within(dialog).getByRole('button', { name: 'Cancel' })).toHaveFocus()

      // Cancel changes nothing: no reload.
      fireEvent.click(within(dialog).getByRole('button', { name: 'Cancel' }))
      await waitFor(() => expect(screen.queryByRole('dialog', { name: /revert to saved/i })).not.toBeInTheDocument())
      expect(mockScene.load).toHaveBeenCalledTimes(1)
    })

    it('does nothing for a document with no file to return to', async () => {
      vi.mocked(fakeFileHost.openAny).mockResolvedValueOnce({
        kind: 'hew',
        name: 'my-house.hew',
        bytes: new Uint8Array([7, 7, 7]),
        handle: null, // the browser download fallback leaves no handle
      })
      await renderAndLoad()
      triggerOpen()
      expect(await screen.findByText('my-house.hew')).toBeInTheDocument()
      dirtyIt()
      clickRevert()
      expect(screen.queryByRole('dialog', { name: /revert to saved/i })).not.toBeInTheDocument()
    })

    it('Revert re-reads the saved file into the window, clears dirty and history, and says so', async () => {
      const priorCanUndo = mockScene.can_scene_undo
      let history = false
      mockScene.can_scene_undo = () => history
      // A load is a fresh document: the kernel's history is empty again.
      mockScene.load = vi.fn(() => {
        history = false
      })
      try {
        await openSaved()
        history = true
        dirtyIt()
        expect(mockScene.can_scene_undo()).toBe(true)
        clickRevert()
        const dialog = await screen.findByRole('dialog', { name: /revert to saved/i })
        fireEvent.click(within(dialog).getByRole('button', { name: 'Revert' }))

        await waitFor(() => expect(mockScene.load).toHaveBeenLastCalledWith(savedBytes))
        expect(savedHandle.getFile).toHaveBeenCalled()
        expect(await screen.findByText('Reverted to the saved file.')).toBeInTheDocument()
        // Same window, same file, no longer dirty: Revert is off again.
        expect(screen.getByText('my-house.hew')).toBeInTheDocument()
        clickRevert()
        expect(screen.queryByRole('dialog', { name: /revert to saved/i })).not.toBeInTheDocument()
        // The history is gone: nothing left to undo.
        expect(mockScene.can_scene_undo()).toBe(false)
      } finally {
        mockScene.can_scene_undo = priorCanUndo
      }
    })

    // ---- review follow-ups -------------------------------------------------
    const kept = { tag: 'camera-before-revert' }
    // A viewport that has a camera to keep; every other call is a spy.
    const cameraViewport = () => {
      const api: Record<string, unknown> = {
        getCameraState: vi.fn(() => kept),
        applyCameraState: vi.fn(),
        zoomExtents: vi.fn(),
        setRenderMode: vi.fn(),
        getEffectiveHiddenIds: () => ({ objects: [], instances: [] }),
      }
      const proxy = new Proxy(api, {
        get: (t, k) => {
          if (typeof k === 'string' && !(k in t)) t[k] = vi.fn()
          return t[k as string]
        },
      })
      vi.mocked(Viewport).mockImplementation(((props: { apiRef?: { current: unknown } }) => {
        if (props.apiRef !== undefined) props.apiRef.current = proxy
        return null
      }) as never)
      return api as { getCameraState: ReturnType<typeof vi.fn>; applyCameraState: ReturnType<typeof vi.fn>; zoomExtents: ReturnType<typeof vi.fn>; setRenderMode: ReturnType<typeof vi.fn>; setAxesVisible: ReturnType<typeof vi.fn> }
    }
    const confirmRevert = async () => {
      clickRevert()
      const dialog = await screen.findByRole('dialog', { name: /revert to saved/i })
      fireEvent.click(within(dialog).getByRole('button', { name: 'Revert' }))
    }
    afterEach(() => {
      vi.mocked(Viewport).mockImplementation((() => null) as never)
      tauriMode.on = false
      mockScene.at_saved_mark = () => false
    })

    it('keeps the camera the person was looking through (a reload would otherwise reframe)', async () => {
      await openSaved()
      dirtyIt()
      // Installed after the edit: the harness's edit path only reaches the
      // document through a real viewport, which this one is not.
      const api = cameraViewport()
      await confirmRevert()
      expect(await screen.findByText('Reverted to the saved file.')).toBeInTheDocument()
      await waitFor(() => expect(api.applyCameraState).toHaveBeenCalledWith(kept))
    })

    describe('a .skp document', () => {
      const report = {
        container: 'skp2023',
        objects_created: 0,
        lines_added: 0,
        watertight: 0,
        leaky: 0,
        health: { objects: 0, solids: 0, flat_sheets: 0, bent_sheets: 0, cappable: 0, holes: 0, mixed: 0, non_manifold: 0, seam_families: 0 },
        skipped: [],
        textures_missing: [],
        warnings: [],
      }
      const scene = mockScene as unknown as Record<string, unknown>
      beforeEach(() => {
        scene.open_skp_begin = vi.fn(() => ({ phase: 'done', done: 0, total: 0, report }))
        scene.open_skp_step = vi.fn(() => ({ phase: 'done', done: 0, total: 0, report }))
      })
      afterEach(() => {
        delete scene.open_skp_begin
        delete scene.open_skp_step
      })

      it('an open whose reset throws still commits the new file to the session (a Save never writes the old path)', async () => {
        const first = { getFile: vi.fn(async () => new File([], 'first.skp')) }
        const second = { getFile: vi.fn(async () => new File([], 'second.skp')) }
        vi.mocked(fakeFileHost.openAny)
          .mockResolvedValueOnce({ kind: 'skp', name: 'first.skp', bytes: new Uint8Array([8, 8]), handle: first })
          .mockResolvedValueOnce({ kind: 'skp', name: 'second.skp', bytes: new Uint8Array([8, 9]), handle: second })
        scene.save_skp = vi.fn(() => ({ bytes: new Uint8Array([1]), simplified: [], writer_notes: [] }))
        vi.mocked(fakeFileHost.save).mockImplementation(async (_bytes, ref) => ref)
        const priorPaths = mockScene.tag_meta_paths
        const consoleError = vi.spyOn(console, 'error').mockImplementation(() => {})
        try {
          await renderAndLoad()
          triggerOpen()
          const opened = await screen.findByRole('dialog', { name: 'Open report' })
          fireEvent.click(within(opened).getByRole('button', { name: /close|ok|done|continue/i }))
          await waitFor(() => expect(screen.queryByRole('dialog', { name: 'Open report' })).not.toBeInTheDocument())
          expect(await screen.findByText('first.skp')).toBeInTheDocument()

          // The second open swaps the kernel's document, then the app's reset throws.
          mockScene.tag_meta_paths = () => {
            throw new Error('reset blew up')
          }
          triggerOpen()
          expect(await screen.findByText('second.skp')).toBeInTheDocument()
          // The open succeeded: no failure toast, only a console line.
          expect(screen.queryByText(/Open failed/)).not.toBeInTheDocument()
          expect(consoleError.mock.calls.some((c) => String(c[0]).includes('SKP open'))).toBe(true)
          mockScene.tag_meta_paths = priorPaths
          fireEvent.keyDown(window, { key: 's', code: 'KeyS', ctrlKey: true })
          await waitFor(() => expect(fakeFileHost.save).toHaveBeenCalled())
          const ref = vi.mocked(fakeFileHost.save).mock.calls.at(-1)?.[1] as { handle: unknown } | null
          expect(ref?.handle).not.toBe(first)
        } finally {
          consoleError.mockRestore()
          mockScene.tag_meta_paths = priorPaths
          delete scene.save_skp
        }
      })

      it('a Save pressed the moment the title names the opened file writes that file', async () => {
        const first = { getFile: vi.fn(async () => new File([], 'first.skp')) }
        const second = { getFile: vi.fn(async () => new File([], 'second.skp')) }
        vi.mocked(fakeFileHost.openAny)
          .mockResolvedValueOnce({ kind: 'skp', name: 'first.skp', bytes: new Uint8Array([8, 8]), handle: first })
          .mockResolvedValueOnce({ kind: 'skp', name: 'second.skp', bytes: new Uint8Array([8, 9]), handle: second })
        scene.save_skp = vi.fn(() => ({ bytes: new Uint8Array([1]), simplified: [], writer_notes: [] }))
        vi.mocked(fakeFileHost.save).mockImplementation(async (_bytes, ref) => ref)
        try {
          await renderAndLoad()
          triggerOpen()
          const opened = await screen.findByRole('dialog', { name: 'Open report' })
          fireEvent.click(within(opened).getByRole('button', { name: /close|ok|done|continue/i }))
          await waitFor(() => expect(screen.queryByRole('dialog', { name: 'Open report' })).not.toBeInTheDocument())
          expect(await screen.findByText('first.skp')).toBeInTheDocument()

          // Pressed from a mutation observer: after React has put the new name
          // on screen and before anything it left for a later task.
          let observer: MutationObserver | undefined
          const pressed = new Promise<void>((resolve) => {
            observer = new MutationObserver(() => {
              if (screen.queryByText('second.skp') === null) return
              observer?.disconnect()
              fireEvent.keyDown(window, { key: 's', code: 'KeyS', ctrlKey: true })
              resolve()
            })
            observer.observe(document.body, { subtree: true, childList: true, characterData: true })
          })
          triggerOpen()
          await pressed
          await waitFor(() => expect(fakeFileHost.save).toHaveBeenCalled())
          const ref = vi.mocked(fakeFileHost.save).mock.calls.at(-1)?.[1] as { handle: unknown } | null
          expect(ref?.handle).toBe(second)
        } finally {
          delete scene.save_skp
        }
      })

      it('revert keeps the camera, does not zoom to fit, and does not reopen the import report', async () => {
        vi.mocked(fakeFileHost.openAny).mockResolvedValueOnce({
          kind: 'skp',
          name: 'house.skp',
          bytes: new Uint8Array([8, 8]),
          handle: savedHandle,
        })
        await renderAndLoad()
        triggerOpen()
        // Opening shows the report once; the person dismisses it.
        const opened = await screen.findByRole('dialog', { name: 'Open report' })
        fireEvent.click(within(opened).getByRole('button', { name: /close|ok|done|continue/i }))
        await waitFor(() => expect(screen.queryByRole('dialog', { name: 'Open report' })).not.toBeInTheDocument())
        // Opening frames the model on the next animation frame. Let that frame
        // run before the camera spy goes in, or its zoom is counted as the revert's.
        await act(() => new Promise<void>((resolve) => requestAnimationFrame(() => resolve())))
        dirtyIt()
        const api = cameraViewport()

        await confirmRevert()
        expect(await screen.findByText('Reverted to the saved file.')).toBeInTheDocument()
        await waitFor(() => expect(api.applyCameraState).toHaveBeenCalledWith(kept))
        expect(api.zoomExtents).not.toHaveBeenCalled()
        expect(screen.queryByRole('dialog', { name: 'Open report' })).not.toBeInTheDocument()
      })

      describe('that opened only in part', () => {
        const partial = { ...report, incomplete: true }
        beforeEach(() => {
          scene.open_skp_begin = vi.fn(() => ({ phase: 'done', done: 0, total: 0, report: partial }))
          scene.open_skp_step = vi.fn(() => ({ phase: 'done', done: 0, total: 0, report: partial }))
          scene.save_skp = vi.fn(() => ({ bytes: new Uint8Array([1]), simplified: [], writer_notes: [] }))
          vi.mocked(fakeFileHost.openAny).mockResolvedValueOnce({
            kind: 'skp',
            name: 'house.skp',
            bytes: new Uint8Array([8, 8]),
            handle: savedHandle,
          })
        })
        afterEach(() => {
          delete scene.save_skp
        })
        const openAndDismiss = async () => {
          await renderAndLoad()
          triggerOpen()
          const opened = await screen.findByRole('dialog', { name: 'Open report' })
          fireEvent.click(within(opened).getByRole('button', { name: /^ok$/i }))
          await waitFor(() => expect(screen.queryByRole('dialog', { name: 'Open report' })).not.toBeInTheDocument())
        }

        it('says Save will not write over the original file', async () => {
          await renderAndLoad()
          triggerOpen()
          const opened = await screen.findByRole('dialog', { name: 'Open report' })
          expect(opened.textContent).toMatch(/couldn’t read all of this file/)
          expect(opened.textContent).toMatch(/won’t save over the original file/)
        })

        it('Save asks where to put the document and never writes the original', async () => {
          await openAndDismiss()
          fireEvent.keyDown(window, { key: 's', code: 'KeyS', ctrlKey: true })
          expect(await screen.findByRole('dialog', { name: /^save as$/i })).toBeInTheDocument()
          expect(fakeFileHost.save).not.toHaveBeenCalled()
        })

        it('a revert that finds the file cut short since says so and gives up the binding', async () => {
          const whole = { phase: 'done', done: 0, total: 0, report }
          scene.open_skp_begin = vi.fn().mockReturnValueOnce(whole).mockReturnValue({ ...whole, report: partial })
          await openAndDismiss()
          dirtyIt()
          await confirmRevert()
          const opened = await screen.findByRole('dialog', { name: 'Open report' })
          fireEvent.click(within(opened).getByRole('button', { name: /^ok$/i }))
          fireEvent.keyDown(window, { key: 's', code: 'KeyS', ctrlKey: true })
          expect(await screen.findByRole('dialog', { name: /^save as$/i })).toBeInTheDocument()
          expect(fakeFileHost.save).not.toHaveBeenCalled()
        })

        it('the recovery copy of it is not bound to the original file', async () => {
          await openAndDismiss()
          recoveryState.write.mockClear()
          vi.useFakeTimers()
          try {
            dirtyIt()
            await act(() => vi.advanceTimersByTimeAsync(AUTOSAVE_INTERVAL_MS + 100))
          } finally {
            vi.useRealTimers()
          }
          expect(recoveryState.write).toHaveBeenCalled()
          const meta = recoveryState.write.mock.calls.at(-1)?.[1] as { path: string | null; format: string; name: string }
          expect(meta.path).toBeNull()
          expect(meta.name).toBe('house')
        })
      })

      it('announces the opened .skp once, with its name and path, not the blank placeholder', async () => {
        vi.mocked(fakeFileHost.openAny).mockResolvedValueOnce({
          kind: 'skp',
          name: 'house.skp',
          bytes: new Uint8Array([8, 8]),
          handle: '/tmp/house.skp',
        })
        await renderAndLoad()
        vi.mocked(mockScene.note_document_event).mockClear()
        triggerOpen()
        await screen.findByRole('dialog', { name: 'Open report' })
        const opened = vi
          .mocked(mockScene.note_document_event)
          .mock.calls.filter(([kind]) => kind === 'opened')
        // The event carries the file's own version, not a container family.
        expect(opened).toEqual([['opened', 'house.skp', '/tmp/house.skp', 'skp2023']])
      })

      describe('opened as a version, its format is the file\'s own', () => {
        const withContainer = (container: string) => {
          const r = { ...report, container }
          scene.open_skp_begin = vi.fn(() => ({ phase: 'done', done: 0, total: 0, report: r }))
          scene.open_skp_step = vi.fn(() => ({ phase: 'done', done: 0, total: 0, report: r }))
          scene.save_skp = vi.fn(() => ({ bytes: new Uint8Array([1]), simplified: [], writer_notes: [] }))
          vi.mocked(fakeFileHost.save).mockImplementation(async (_bytes, ref) => ref)
          vi.mocked(fakeFileHost.openAny).mockResolvedValueOnce({
            kind: 'skp',
            name: 'house.skp',
            bytes: new Uint8Array([8, 8]),
            handle: '/tmp/house.skp',
          })
        }
        afterEach(() => {
          delete scene.save_skp
        })
        const openAndSave = async () => {
          await renderAndLoad()
          triggerOpen()
          const opened = await screen.findByRole('dialog', { name: 'Open report' })
          fireEvent.click(within(opened).getByRole('button', { name: /close|ok|done|continue/i }))
          await waitFor(() => expect(screen.queryByRole('dialog', { name: 'Open report' })).not.toBeInTheDocument())
          fireEvent.keyDown(window, { key: 's', code: 'KeyS', ctrlKey: true })
          await waitFor(() => expect(fakeFileHost.save).toHaveBeenCalledOnce())
        }

        it('a plain Save of a 2023 file writes 2023', async () => {
          withContainer('skp2023')
          await openAndSave()
          expect(scene.save_skp).toHaveBeenCalledWith('skp2023', expect.any(String), false)
          expect(vi.mocked(fakeFileHost.save).mock.calls[0][1]).toMatchObject({ format: 'skp2023' })
        })

        it('a file whose year Hew cannot name saves by content, as skp', async () => {
          withContainer('skp')
          await openAndSave()
          expect(scene.save_skp).toHaveBeenCalledWith('skp', expect.any(String), false)
        })

        it('an empty container answer is still a SketchUp file, never a Hew one', async () => {
          withContainer('')
          await openAndSave()
          expect(scene.save_skp).toHaveBeenCalledWith('skp', expect.any(String), false)
        })
      })

      it('holds a second Revert while another .skp open is still stepping, with no toast', async () => {
        vi.mocked(fakeFileHost.openAny).mockResolvedValueOnce({
          kind: 'skp',
          name: 'house.skp',
          bytes: new Uint8Array([8, 8]),
          handle: savedHandle,
        })
        await renderAndLoad()
        triggerOpen()
        const opened = await screen.findByRole('dialog', { name: 'Open report' })
        fireEvent.click(within(opened).getByRole('button', { name: /close|ok|done|continue/i }))
        dirtyIt()
        // The first revert's open keeps stepping until the test lets it end.
        let finish = false
        scene.open_skp_begin = vi.fn(() => ({ phase: 'read', done: 0, total: 1, report }))
        scene.open_skp_step = vi.fn(() =>
          finish ? { phase: 'done', done: 1, total: 1, report } : { phase: 'read', done: 0, total: 1 },
        )
        try {
          await confirmRevert()
          await waitFor(() => expect(scene.open_skp_begin).toHaveBeenCalled())
          // A second revert while that open is still stepping is held: the
          // command does not run and says nothing, as the open's overlay is up.
          clickRevert()
          await new Promise((r) => setTimeout(r, 150))
          expect(screen.queryByRole('dialog', { name: /revert to saved/i })).not.toBeInTheDocument()
          expect(screen.queryByText('Another file is still opening; try again in a moment.')).not.toBeInTheDocument()
        } finally {
          finish = true
        }
        await screen.findByText('Reverted to the saved file.')
      })

      // The document is half built between the steps of an open: nothing may
      // write it, to the person's file or to the recovery store.
      describe('while a stepped open is running, nothing saves the document', () => {
        beforeEach(() => {
          scene.save_skp = vi.fn(() => ({ bytes: new Uint8Array([1]), simplified: [], writer_notes: [] }))
          vi.mocked(fakeFileHost.save).mockImplementation(async (_bytes, ref) => ref)
        })
        afterEach(() => {
          vi.useRealTimers()
          delete scene.save_skp
        })

        // From here on an open keeps stepping until the returned call.
        const holdOpen = () => {
          let finish = false
          scene.open_skp_begin = vi.fn(() => ({ phase: 'read', done: 0, total: 1, report }))
          scene.open_skp_step = vi.fn(() =>
            finish ? { phase: 'done', done: 1, total: 1, report } : { phase: 'read', done: 0, total: 1 },
          )
          return () => { finish = true }
        }
        const pickSkp = () =>
          vi.mocked(fakeFileHost.openAny).mockResolvedValueOnce({
            kind: 'skp',
            name: 'house.skp',
            bytes: new Uint8Array([8, 8]),
            handle: savedHandle,
          })
        const dismissReport = async () => {
          const opened = await screen.findByRole('dialog', { name: 'Open report' })
          fireEvent.click(within(opened).getByRole('button', { name: /close|ok|done|continue/i }))
          await waitFor(() => expect(screen.queryByRole('dialog', { name: 'Open report' })).not.toBeInTheDocument())
        }
        // house.skp is open with unsaved changes, and a second open of it
        // (Revert) is part way through: the window still names the file.
        const midReopen = async () => {
          pickSkp()
          await renderAndLoad()
          triggerOpen()
          await dismissReport()
          dirtyIt()
          const finish = holdOpen()
          await confirmRevert()
          await waitFor(() => expect(scene.open_skp_step).toHaveBeenCalled())
          vi.mocked(mockScene.note_document_event).mockClear()
          return async () => {
            finish()
            await screen.findByText('Reverted to the saved file.')
          }
        }
        // Long enough for a save that was let through to reach the file host.
        const settleAWhile = () => act(() => new Promise<void>((resolve) => setTimeout(resolve, 50)))
        const expectNothingSaved = () => {
          expect(scene.save_skp).not.toHaveBeenCalled()
          expect(fakeFileHost.save).not.toHaveBeenCalled()
          expect(fakeFileHost.saveAs).not.toHaveBeenCalled()
          expect(screen.queryByRole('dialog', { name: /^save as$/i })).not.toBeInTheDocument()
          const willSave = vi
            .mocked(mockScene.note_document_event)
            .mock.calls.filter(([kind]) => kind === 'will_save' || kind === 'saved')
          expect(willSave).toEqual([])
        }
        const pressSave = (shiftKey = false) =>
          fireEvent.keyDown(window, { key: shiftKey ? 'S' : 's', code: 'KeyS', ctrlKey: true, shiftKey })
        const chooseFileMenu = (item: string) => {
          fireEvent.click(screen.getByRole('button', { name: /^file$/i }))
          fireEvent.mouseDown(menubar().getByText(item))
        }

        it('the Save shortcut does nothing, and works again once the open lands', async () => {
          const land = await midReopen()
          const bridge = liveBridge.deps as { isOpeningDocument: () => boolean }
          try {
            // What the live bridge and the plugin host refuse a forwarded save by.
            expect(bridge.isOpeningDocument()).toBe(true)
            pressSave()
            await settleAWhile()
            expectNothingSaved()
          } finally {
            await land()
          }
          expect(bridge.isOpeningDocument()).toBe(false)
          pressSave()
          await waitFor(() => expect(fakeFileHost.save).toHaveBeenCalledOnce())
        })

        it('the Save shortcut does not turn into Save As on the first open, before the window has a file', async () => {
          pickSkp()
          await renderAndLoad()
          const finish = holdOpen()
          try {
            triggerOpen()
            await waitFor(() => expect(scene.open_skp_step).toHaveBeenCalled())
            vi.mocked(mockScene.note_document_event).mockClear()
            pressSave()
            await settleAWhile()
            expectNothingSaved()
          } finally {
            finish()
          }
          await screen.findByRole('dialog', { name: 'Open report' })
        })

        it('the Save As shortcut does nothing', async () => {
          const land = await midReopen()
          try {
            pressSave(true)
            await settleAWhile()
            expectNothingSaved()
          } finally {
            await land()
          }
          pressSave(true)
          expect(await screen.findByRole('dialog', { name: /^save as$/i })).toBeInTheDocument()
        })

        it('File ▸ Save does nothing', async () => {
          const land = await midReopen()
          try {
            chooseFileMenu('Save')
            await settleAWhile()
            expectNothingSaved()
          } finally {
            await land()
          }
        })

        it('File ▸ Save As… does nothing', async () => {
          const land = await midReopen()
          try {
            chooseFileMenu('Save As…')
            await settleAWhile()
            expectNothingSaved()
          } finally {
            await land()
          }
        })

        it('File ▸ New, a discarding command, is held: no dialog, no load', async () => {
          const land = await midReopen()
          try {
            const loads = mockScene.load.mock.calls.length
            vi.mocked(mockScene.note_document_event).mockClear()
            // New is a document command: held while the open is pending, so
            // it asks nothing and discards nothing.
            chooseFileMenu('New')
            await settleAWhile()
            expectNothingSaved()
            expect(screen.queryByRole('dialog', { name: /unsaved changes/i })).not.toBeInTheDocument()
            expect(mockScene.load).toHaveBeenCalledTimes(loads)
          } finally {
            await land()
          }
        })

        it.each([
          ['in place', {}],
          ['to a named path', { path: '/tmp/other.skp' }],
          ['as a copy', { path: '/tmp/copy.skp', copy: true }],
        ])('the live hew.doc.save %s answers document_busy', async (_name, args) => {
          const land = await midReopen()
          try {
            await waitFor(() => expect(liveBridge.runOp).not.toBeNull())
            let outcome: unknown
            await act(async () => { outcome = await liveBridge.runOp!('save', args) })
            expect(outcome).toMatchObject({ ok: false, refusal: 'document_busy' })
            expectNothingSaved()
          } finally {
            await land()
          }
          // Once the open has landed the same request reaches the file. (Its
          // answer depends on the kernel's saved mark, which this mock has not.)
          await act(async () => { await liveBridge.runOp!('save', args) })
          expect(fakeFileHost.save).toHaveBeenCalledOnce()
        })

        it('the autosave tick writes no recovery snapshot', async () => {
          const land = await midReopen()
          const originalSave = mockScene.save
          const serialize = vi.fn(() => new Uint8Array())
          mockScene.save = serialize
          recoveryState.write.mockClear()
          recoveryState.writeSource.mockClear()
          try {
            // A change during the open arms the tick, on the fake clock. Frames stay real: faking them too
            // would re-render the open's progress hundreds of times.
            vi.useFakeTimers({ toFake: ['setTimeout', 'clearTimeout'] })
            dirtyIt()
            await act(async () => {
              await vi.advanceTimersByTimeAsync(AUTOSAVE_INTERVAL_MS * 2)
            })
            expect(serialize).not.toHaveBeenCalled()
            expect(recoveryState.write).not.toHaveBeenCalled()
            expect(recoveryState.writeSource).not.toHaveBeenCalled()
          } finally {
            mockScene.save = originalSave
            vi.useRealTimers()
            await land()
          }
          // The revert's recovery clears run after its toast. Let them finish before arming the
          // fake clock: a clear that starts after the next change cancels that change's tick.
          for (let stable = 0; stable < 2; ) {
            const seen = recoveryState.clear.mock.calls.length
            await settleAWhile()
            stable = recoveryState.clear.mock.calls.length === seen ? stable + 1 : 0
          }
          // The same change, once the open has landed, is autosaved.
          vi.useFakeTimers({ toFake: ['setTimeout', 'clearTimeout'] })
          dirtyIt()
          await act(async () => {
            await vi.advanceTimersByTimeAsync(AUTOSAVE_INTERVAL_MS * 2)
          })
          expect(recoveryState.write).toHaveBeenCalled()
        })
      })
    })

    it('a change to the document while the file is being read cancels the revert and says so', async () => {
      await openSaved()
      dirtyIt()
      let finishRead: (f: File) => void = () => {}
      savedHandle.getFile.mockImplementationOnce(() => new Promise<File>((r) => { finishRead = r }))
      await confirmRevert()
      await waitFor(() => expect(savedHandle.getFile).toHaveBeenCalledTimes(1))

      // Meanwhile the person starts a New document, discarding the edits.
      fireEvent.click(screen.getByRole('button', { name: /^file$/i }))
      fireEvent.mouseDown(menubar().getByText('New'))
      const discard = await screen.findByRole('dialog', { name: /unsaved changes/i })
      fireEvent.click(within(discard).getByRole('button', { name: /don.t save/i }))
      expect(await screen.findByText('Untitled')).toBeInTheDocument()
      const loadsBefore = mockScene.load.mock.calls.length

      finishRead(new File([savedBytes], 'my-house.hew'))
      // A generous wait: under a loaded full-suite run the toast can take
      // longer than the 1 s default to land, and it is not the thing under test.
      expect(
        await screen.findByText('Revert canceled: the document changed while the file was being read.', undefined, { timeout: 10000 }),
      ).toBeInTheDocument()
      expect(mockScene.load).toHaveBeenCalledTimes(loadsBefore)
      expect(screen.queryByText('Reverted to the saved file.')).not.toBeInTheDocument()
    })

    it('a read that lands before a New document has settled still cancels the revert', async () => {
      await openSaved()
      dirtyIt()
      let finishRead: (f: File) => void = () => {}
      savedHandle.getFile.mockImplementationOnce(() => new Promise<File>((r) => { finishRead = r }))
      await confirmRevert()
      await waitFor(() => expect(savedHandle.getFile).toHaveBeenCalledTimes(1))
      fireEvent.click(screen.getByRole('button', { name: /^file$/i }))
      fireEvent.mouseDown(menubar().getByText('New'))
      const discard = await screen.findByRole('dialog', { name: /unsaved changes/i })
      const loadsBefore = mockScene.load.mock.calls.length

      // One act scope: the New document's state is still queued, with nothing
      // rendered or committed, when the read lands.
      await act(async () => {
        fireEvent.click(within(discard).getByRole('button', { name: /don.t save/i }))
        await new Promise((r) => setTimeout(r, 0))
        finishRead(new File([savedBytes], 'my-house.hew'))
        await new Promise((r) => setTimeout(r, 50))
      })

      expect(
        await screen.findByText('Revert canceled: the document changed while the file was being read.'),
      ).toBeInTheDocument()
      expect(screen.getByText('Untitled')).toBeInTheDocument()
      // The one load is New's blank document.
      expect(mockScene.load).toHaveBeenCalledTimes(loadsBefore + 1)
    })

    it('a document that went clean while the file was being read is left alone, quietly', async () => {
      await openSaved()
      dirtyIt()
      let finishRead: (f: File) => void = () => {}
      savedHandle.getFile.mockImplementationOnce(() => new Promise<File>((r) => { finishRead = r }))
      await confirmRevert()
      await waitFor(() => expect(savedHandle.getFile).toHaveBeenCalledTimes(1))
      // Undo back to the saved mark: the next change reports "at saved mark".
      mockScene.at_saved_mark = () => true
      dirtyIt()
      await act(async () => {})
      // The document reads clean again: Revert is off.
      clickRevert()
      expect(screen.queryByRole('dialog', { name: /revert to saved/i })).not.toBeInTheDocument()
      const loadsBefore = mockScene.load.mock.calls.length

      finishRead(new File([savedBytes], 'my-house.hew'))
      await act(async () => { await Promise.resolve() })
      await new Promise((r) => setTimeout(r, 20))
      expect(mockScene.load).toHaveBeenCalledTimes(loadsBefore)
      expect(screen.queryByText('Reverted to the saved file.')).not.toBeInTheDocument()
      expect(screen.queryByText(/revert canceled/i)).not.toBeInTheDocument()
      // The refusal is spoken, once.
      expect(screen.getAllByText('Nothing to revert: the document is already at its saved state.')).toHaveLength(1)
    })

    it('an edit made while the file is being read cancels the revert and keeps the edit', async () => {
      await openSaved()
      dirtyIt()
      let depth = 3
      const priorDepth = mockScene.undo_depth
      mockScene.undo_depth = () => depth
      try {
        let finishRead: (f: File) => void = () => {}
        savedHandle.getFile.mockImplementationOnce(() => new Promise<File>((r) => { finishRead = r }))
        await confirmRevert()
        await waitFor(() => expect(savedHandle.getFile).toHaveBeenCalledTimes(1))
        // Same file, still dirty, but one more edit lands while the read is pending.
        depth = 4
        const loadsBefore = mockScene.load.mock.calls.length

        finishRead(new File([savedBytes], 'my-house.hew'))
        expect(
          await screen.findByText('Revert canceled: the document changed while the file was being read.'),
        ).toBeInTheDocument()
        expect(mockScene.load).toHaveBeenCalledTimes(loadsBefore)
        expect(screen.queryByText('Reverted to the saved file.')).not.toBeInTheDocument()
      } finally {
        mockScene.undo_depth = priorDepth
      }
    })

    describe('View ▸ X-ray and Wireframe', () => {
      const openView = () => {
        if (menubar().queryByText('X-ray') === null) fireEvent.click(screen.getByRole('button', { name: /^view$/i }))
      }
      const toggle = (label: string) => {
        openView()
        fireEvent.mouseDown(menubar().getByText(label))
      }
      const checked = (label: string) => {
        openView()
        return (menubar().getByText(label).closest('div')?.textContent ?? '').includes('✓')
      }

      it('X-ray and Wireframe are one mode: choosing one turns the other off, choosing it again returns to Shaded', async () => {
        const api = cameraViewport()
        await renderAndLoad()
        toggle('X-ray')
        await waitFor(() => expect(api.setRenderMode).toHaveBeenLastCalledWith('xray'))
        expect(checked('X-ray')).toBe(true)
        expect(checked('Wireframe')).toBe(false)
        toggle('Wireframe')
        await waitFor(() => expect(api.setRenderMode).toHaveBeenLastCalledWith('wireframe'))
        expect(checked('Wireframe')).toBe(true)
        expect(checked('X-ray')).toBe(false)
        toggle('X-ray')
        await waitFor(() => expect(api.setRenderMode).toHaveBeenLastCalledWith('xray'))
        expect(checked('Wireframe')).toBe(false)
        toggle('X-ray')
        await waitFor(() => expect(api.setRenderMode).toHaveBeenLastCalledWith('shaded'))
        expect(checked('X-ray')).toBe(false)
        expect(checked('Wireframe')).toBe(false)
      })

      it('File ▸ New resets the mode to Shaded', async () => {
        const api = cameraViewport()
        await renderAndLoad()
        toggle('Wireframe')
        await waitFor(() => expect(api.setRenderMode).toHaveBeenLastCalledWith('wireframe'))
        fireEvent.click(screen.getByRole('button', { name: /^file$/i }))
        fireEvent.mouseDown(menubar().getByText('New'))
        const discard = screen.queryByRole('dialog', { name: /unsaved changes/i })
        if (discard !== null) fireEvent.click(within(discard).getByRole('button', { name: /don.t save/i }))
        await waitFor(() => expect(api.setRenderMode).toHaveBeenLastCalledWith('shaded'))
        expect(checked('X-ray')).toBe(false)
        expect(checked('Wireframe')).toBe(false)
      })

      it('File ▸ New shows the axes again after View ▸ Axes was turned off', async () => {
        const api = cameraViewport()
        await renderAndLoad()
        toggle('Axes')
        await waitFor(() => expect(api.setAxesVisible).toHaveBeenLastCalledWith(false))
        fireEvent.click(screen.getByRole('button', { name: /^file$/i }))
        fireEvent.mouseDown(menubar().getByText('New'))
        const discard = screen.queryByRole('dialog', { name: /unsaved changes/i })
        if (discard !== null) fireEvent.click(within(discard).getByRole('button', { name: /don.t save/i }))
        await waitFor(() => expect(api.setAxesVisible).toHaveBeenLastCalledWith(true))
        expect(checked('Axes')).toBe(true)
      })

      it('Revert to Saved keeps the render mode the window is in', async () => {
        await openSaved()
        dirtyIt()
        const api = cameraViewport()
        toggle('Wireframe')
        await waitFor(() => expect(api.setRenderMode).toHaveBeenLastCalledWith('wireframe'))
        await confirmRevert()
        expect(await screen.findByText('Reverted to the saved file.')).toBeInTheDocument()
        expect(api.setRenderMode).toHaveBeenLastCalledWith('wireframe')
        expect(checked('Wireframe')).toBe(true)
      })
    })

    describe('the live hew.doc.revert operation', () => {
      it('says the document was never saved when it has changes but no file', async () => {
        vi.mocked(fakeFileHost.openAny).mockResolvedValueOnce({
          kind: 'hew',
          name: 'my-house.hew',
          bytes: new Uint8Array([7, 7, 7]),
          handle: null,
        })
        await renderAndLoad()
        triggerOpen()
        expect(await screen.findByText('my-house.hew')).toBeInTheDocument()
        dirtyIt()
        await waitFor(() => expect(liveBridge.runOp).not.toBeNull())
        expect(await liveBridge.runOp!('revert', {})).toEqual({
          ok: false,
          refusal: 'nothing_to_revert',
          message: 'There is nothing to revert to: this document has not been saved to a file yet.',
        })
      })

      it('says there are no changes when the document is clean', async () => {
        await openSaved()
        await waitFor(() => expect(liveBridge.runOp).not.toBeNull())
        expect(await liveBridge.runOp!('revert', {})).toEqual({
          ok: false,
          refusal: 'nothing_to_revert',
          message: 'There is nothing to revert: the document has no changes since the last save.',
        })
      })

      it('reverts without asking, and the crash snapshot and recents entry follow (web)', async () => {
        await openSaved()
        dirtyIt()
        recoveryState.clear.mockClear()
        vi.mocked(recordRecent).mockClear()
        await waitFor(() => expect(liveBridge.runOp).not.toBeNull())
        expect(await liveBridge.runOp!('revert', {})).toEqual({ ok: true })
        expect(screen.queryByRole('dialog', { name: /revert to saved/i })).not.toBeInTheDocument()
        expect(recoveryState.clear).toHaveBeenCalled()
        expect(vi.mocked(recordRecent)).toHaveBeenCalledWith(savedBytes, 'my-house.hew')
      })

      it('reads a desktop path with read_file and pushes it to the recents list', async () => {
        vi.mocked(fakeFileHost.openAny).mockResolvedValueOnce({
          kind: 'hew',
          name: 'my-house.hew',
          bytes: new Uint8Array([7, 7, 7]),
          handle: '/tmp/my-house.hew',
        })
        await renderAndLoad()
        triggerOpen()
        expect(await screen.findByText('my-house.hew')).toBeInTheDocument()
        dirtyIt()
        tauriMode.on = true
        tauriCore.invoke.mockClear()
        tauriCore.invoke.mockImplementation(async (cmd: string) =>
          cmd === 'read_file' ? savedBytes.buffer.slice(0) : undefined,
        )
        recoveryState.clear.mockClear()
        await waitFor(() => expect(liveBridge.runOp).not.toBeNull())
        expect(await liveBridge.runOp!('revert', {})).toEqual({ ok: true })
        expect(tauriCore.invoke).toHaveBeenCalledWith('read_file', { path: '/tmp/my-house.hew' })
        await waitFor(() =>
          expect(tauriCore.invoke).toHaveBeenCalledWith('push_recent', { path: '/tmp/my-house.hew' }),
        )
        expect(recoveryState.clear).toHaveBeenCalled()
        // The replacement is announced with the file's path, like the
        // `document_closed` before it.
        expect(mockScene.note_document_event).toHaveBeenCalledWith(
          'opened',
          'my-house.hew',
          '/tmp/my-house.hew',
          undefined,
        )
      })
    })

    // The shell checks a client's `expect_generation` before it asks the
    // window to act, but an edit can land between the two. The window
    // compares again, before anything else, for the operations that write,
    // replace or close the document.
    describe('a live operation with expect_generation', () => {
      // The history generation the mock scene reports is 5.
      const moved = {
        ok: false,
        refusal: 'generation_moved',
        message: 'The document changed since this envelope was computed. Read it again and resend.',
        detail: { expected: 4, actual: 5 },
      }
      const ready = async () => {
        await openSaved()
        dirtyIt()
        await waitFor(() => expect(liveBridge.runOp).not.toBeNull())
        recoveryState.clear.mockClear()
        savedHandle.getFile.mockClear()
        // A save that lands answers the file it wrote.
        vi.mocked(fakeFileHost.save).mockReset().mockResolvedValue({ name: 'my-house.hew', format: 'hew', handle: savedHandle })
        return mockScene.load.mock.calls.length
      }
      const nothingRan = async (loadsBefore: number) => {
        await act(async () => { await new Promise((r) => setTimeout(r, 20)) })
        expect(fakeFileHost.save).not.toHaveBeenCalled()
        expect(savedHandle.getFile).not.toHaveBeenCalled()
        expect(mockScene.load).toHaveBeenCalledTimes(loadsBefore)
        expect(recoveryState.clear).not.toHaveBeenCalled()
        expect(screen.getByText('my-house.hew')).toBeInTheDocument()
      }

      it.each([
        ['save', { path: null, copy: false }],
        ['save', { path: '/tmp/copy.hew', copy: true }],
        ['revert', {}],
        ['close', { discard: true }],
        // Without discard, a changed document would refuse unsaved_changes:
        // the generation comes first.
        ['close', { discard: false }],
      ])('%s %o refuses a stale value before it does anything', async (op, args) => {
        const loadsBefore = await ready()
        expect(await liveBridge.runOp!(op, { ...args, expect_generation: 4 })).toEqual(moved)
        await nothingRan(loadsBefore)
      })

      it.each(['save', 'revert', 'close'])('%s refuses a stale value ahead of document_busy', async (op) => {
        const loadsBefore = await ready()
        const priorBusy = mockScene.busy
        try {
          mockScene.busy = () => true
          expect(await liveBridge.runOp!(op, { expect_generation: 4 })).toEqual(moved)
          // A current value refuses as it does with none.
          expect(await liveBridge.runOp!(op, { expect_generation: 5 })).toMatchObject({
            ok: false,
            refusal: 'document_busy',
          })
          await nothingRan(loadsBefore)
        } finally {
          mockScene.busy = priorBusy
        }
      })

      describe.each([
        ['a current value', { expect_generation: 5 }],
        ['no value', {}],
      ])('with %s', (_name, generation) => {
        it('saves', async () => {
          await ready()
          // The kernel's saved mark, as a save leaves it (restored after each test).
          mockScene.at_saved_mark = () => true
          expect(await liveBridge.runOp!('save', { path: null, copy: false, ...generation })).toEqual({ ok: true })
          expect(fakeFileHost.save).toHaveBeenCalled()
        })

        it('reverts', async () => {
          await ready()
          expect(await liveBridge.runOp!('revert', { ...generation })).toEqual({ ok: true })
          expect(savedHandle.getFile).toHaveBeenCalled()
        })

        it('closes', async () => {
          await ready()
          // afterReply destroys the window; the bridge runs it, not this test.
          expect(await liveBridge.runOp!('close', { discard: true, ...generation })).toMatchObject({ ok: true })
          expect(recoveryState.clear).toHaveBeenCalled()
        })
      })
    })

    it('a saved file that cannot be read leaves the document as it was', async () => {
      await openSaved()
      dirtyIt()
      savedHandle.getFile.mockRejectedValueOnce(new Error('gone'))
      clickRevert()
      const dialog = await screen.findByRole('dialog', { name: /revert to saved/i })
      fireEvent.click(within(dialog).getByRole('button', { name: 'Revert' }))
      expect(await screen.findByText(/revert failed/i)).toBeInTheDocument()
      expect(mockScene.load).toHaveBeenCalledTimes(1)
    })
  })
})

// ---------------------------------------------------------------------------
// isPristineDocument — the predicate File ▸ Open (and, aligned, File ▸ New)
// use to decide whether the current window may be reused in place. Stricter
// than a bare "scene is empty" check: a saved-then-emptied document
// (currentRef set, but every entity since deleted) must NOT be treated as
// pristine, or reusing the window would silently abandon that file's editing
// session (undo history, its crash-recovery snapshot, the association
// itself) with no prompt at all.
// ---------------------------------------------------------------------------
describe('isPristineDocument', () => {
  const emptyIds = () => new BigUint64Array()
  const oneId = () => BigUint64Array.from([1n])
  const emptyScene = { object_ids: emptyIds, group_ids: emptyIds, instance_ids: emptyIds, sketch_ids: emptyIds } as unknown as Scene
  const nonEmptyScene = { object_ids: oneId, group_ids: emptyIds, instance_ids: emptyIds, sketch_ids: emptyIds } as unknown as Scene

  const blankClean: DocSessionState = { currentRef: null, dirty: false, lastEditAt: null, lastSavedAt: null, nonUndoableReasons: new Set() }
  const blankDirty: DocSessionState = { currentRef: null, dirty: true, lastEditAt: 1, lastSavedAt: null, nonUndoableReasons: new Set() }
  const namedClean: DocSessionState = {
    currentRef: { name: 'house.hew', format: 'hew', handle: '/tmp/house.hew' },
    dirty: false,
    lastEditAt: null,
    lastSavedAt: 1,
    nonUndoableReasons: new Set(),
  }
  const namedDirty: DocSessionState = {
    currentRef: { name: 'house.hew', format: 'hew', handle: '/tmp/house.hew' },
    dirty: true,
    lastEditAt: 1,
    lastSavedAt: 1,
    nonUndoableReasons: new Set(),
  }

  it('a fresh blank document (no file, clean, empty scene) is pristine', () => {
    expect(isPristineDocument(blankClean, emptyScene)).toBe(true)
  })

  it('an untitled document with unsaved edits is not pristine, even with an empty scene', () => {
    expect(isPristineDocument(blankDirty, emptyScene)).toBe(false)
  })

  it('a document backed by a named file is not pristine, even clean and empty (saved-then-emptied)', () => {
    expect(isPristineDocument(namedClean, emptyScene)).toBe(false)
  })

  it('a blank/clean session with geometry in the scene is not pristine', () => {
    expect(isPristineDocument(blankClean, nonEmptyScene)).toBe(false)
  })

  it('a named, dirty document with an empty scene is not pristine (both conditions violated at once)', () => {
    expect(isPristineDocument(namedDirty, emptyScene)).toBe(false)
  })
})

describe('App — toast severity', () => {
  /** The onToast prop the App handed the (mocked) Viewport on its last render. */
  function latestOnToast(): (message: string, code?: string) => void {
    const calls = vi.mocked(Viewport).mock.calls
    const props = calls[calls.length - 1][0] as { onToast: (m: string, c?: string) => void }
    return props.onToast
  }

  it('renders error-level kernel refusals as red bubbles, from the single classification source', async () => {
    await renderAndLoad()
    // A group-boolean refusal must render exactly like its sibling
    // OperandNotSolid — one classification source (isErrorLevelCode), used
    // by the log level AND the bubble color alike.
    act(() => latestOnToast()('not solid', 'BooleanOperandNotSolid'))
    const bubble = screen.getByText(/not solid/).closest('div')!
    // Tokenized (Library effort — jsdom doesn't resolve custom properties on
    // inline styles, so the literal var(...) reference is what's observable
    // here; the resolved value is themed via tokens.css's
    // --status-leaky-bg, unit-tested visually by the app's own theme specs).
    expect(bubble.style.background).toBe('var(--status-leaky-bg)')
  })

  it('keeps the raw code out of the toast and in the diagnostic log (KB-20)', async () => {
    await renderAndLoad()
    act(() => latestOnToast()("This object isn't solid.", 'ObjectNotSolid'))
    expect(screen.getByText(/This object isn't solid\./)).toBeInTheDocument()
    expect(screen.queryByText(/ObjectNotSolid/)).not.toBeInTheDocument()
    // The code travels with the report: the log tail the Report Bug dialog sends.
    expect(LogStore.getEntries().some((e) => e.message === "[ObjectNotSolid] This object isn't solid.")).toBe(true)
  })

  it('renders warning-level refusals as neutral bubbles', async () => {
    await renderAndLoad()
    act(() => latestOnToast()('nothing to undo', 'NothingToUndo'))
    const bubble = screen.getByText(/nothing to undo/).closest('div')!
    expect(bubble.style.background).toBe('var(--surface-overlay)')
  })

  it('shows plain words only: the machine code never appears in the bubble', async () => {
    await renderAndLoad()
    act(() => latestOnToast()('nothing to undo', 'NothingToUndo'))
    const bubble = screen.getByText(/nothing to undo/).closest('div')!
    expect(bubble.textContent).not.toContain('NothingToUndo')
    expect(bubble.textContent).not.toContain('[')
  })
})

describe('App — toast timers', () => {
  function latestOnToast(): (message: string, code?: string) => void {
    const calls = vi.mocked(Viewport).mock.calls
    const props = calls[calls.length - 1][0] as { onToast: (m: string, c?: string) => void }
    return props.onToast
  }

  afterEach(() => {
    vi.useRealTimers()
  })

  it('unmounting clears the pending dismiss timer of a toast still on screen', async () => {
    const { unmount } = render(<App />)
    await waitFor(() => screen.getByTitle('Rectangle (R)'), { timeout: 2000 })
    vi.useFakeTimers()
    const setSpy = vi.spyOn(globalThis, 'setTimeout')
    const clearSpy = vi.spyOn(globalThis, 'clearTimeout')

    act(() => latestOnToast()('Nothing to undo', 'NothingToUndo'))
    const dismissCall = setSpy.mock.calls.findIndex(([, ms]) => ms === 4000)
    expect(dismissCall).toBeGreaterThanOrEqual(0)
    const dismissTimer = setSpy.mock.results[dismissCall].value

    unmount()
    const cleared = clearSpy.mock.calls.some(([timer]) => timer === dismissTimer)
    setSpy.mockRestore()
    clearSpy.mockRestore()
    expect(cleared).toBe(true)
  })

  it('a toast raised under StrictMode still dismisses after its timeout', async () => {
    render(<StrictMode><App /></StrictMode>)
    await waitFor(() => screen.getByTitle('Rectangle (R)'), { timeout: 2000 })
    vi.useFakeTimers()

    act(() => latestOnToast()('Nothing to undo', 'NothingToUndo'))
    expect(screen.getByText(/Nothing to undo/)).toBeInTheDocument()
    await act(async () => {
      await vi.advanceTimersByTimeAsync(4000)
    })
    expect(screen.queryByText(/Nothing to undo/)).not.toBeInTheDocument()
  })
})

describe('App — the lock toast', () => {
  function latestOnToast(): (message: string, code?: string) => void {
    const calls = vi.mocked(Viewport).mock.calls
    const props = calls[calls.length - 1][0] as { onToast: (m: string, c?: string) => void }
    return props.onToast
  }
  const lockToasts = () => screen.queryAllByTestId('toast').filter((el) => el.hasAttribute('data-lock-toast'))

  it('never stacks: a second refusal replaces the first', async () => {
    await renderAndLoad()
    act(() => latestOnToast()('Locked', 'LockedNode'))
    act(() => latestOnToast()('Both copies are locked', 'LockedNode'))
    act(() => latestOnToast()('Both copies are locked', 'LockedNode'))
    expect(lockToasts()).toHaveLength(1)
    expect(lockToasts()[0].textContent).toContain('Both copies are locked')
  })

  it('has a close button that dismisses it', async () => {
    await renderAndLoad()
    act(() => latestOnToast()('Locked', 'LockedNode'))
    fireEvent.click(within(lockToasts()[0]).getByRole('button', { name: 'Close' }))
    expect(lockToasts()).toHaveLength(0)
  })

  it('goes away on a press anywhere outside it, without swallowing the press, but not on a press inside', async () => {
    await renderAndLoad()
    act(() => latestOnToast()('Locked', 'LockedNode'))
    fireEvent.pointerDown(lockToasts()[0])
    expect(lockToasts()).toHaveLength(1)
    let reached = false
    const probe = document.createElement('div')
    probe.addEventListener('pointerdown', () => { reached = true })
    document.body.appendChild(probe)
    fireEvent.pointerDown(probe)
    probe.remove()
    expect(reached).toBe(true)
    expect(lockToasts()).toHaveLength(0)
  })

  it('goes away on Escape, which still reaches everything else', async () => {
    await renderAndLoad()
    act(() => latestOnToast()('Locked', 'LockedNode'))
    const e = new KeyboardEvent('keydown', { key: 'Escape', bubbles: true, cancelable: true })
    act(() => { window.dispatchEvent(e) })
    expect(lockToasts()).toHaveLength(0)
    expect(e.defaultPrevented).toBe(false)
  })

  it('leaves other toasts alone, and an identical ordinary toast does not stack', async () => {
    await renderAndLoad()
    act(() => latestOnToast()('nothing to undo', 'NothingToUndo'))
    act(() => latestOnToast()('nothing to undo', 'NothingToUndo'))
    act(() => latestOnToast()('Locked', 'LockedNode'))
    fireEvent.pointerDown(document.body)
    expect(screen.getAllByText('nothing to undo')).toHaveLength(1)
    expect(lockToasts()).toHaveLength(0)
  })
})

describe('App — Smooth surface that can no longer be drawn', () => {
  it('toasts once per object after a commit that touched it, and stays quiet for untouched ones', async () => {
    const m = mockScene as unknown as Record<string, unknown>
    const prior = { smooth_level: m.smooth_level, smooth_surface_available: m.smooth_surface_available, object_name: m.object_name }
    m.smooth_level = vi.fn((id: bigint) => (id === 5n ? 2 : 0))
    m.smooth_surface_available = vi.fn(() => false)
    m.object_name = vi.fn(() => 'Vase')
    try {
      await renderAndLoad()
      const calls = vi.mocked(Viewport).mock.calls
      const sceneChange = () =>
        (calls[calls.length - 1][0] as { onSceneChange: (w: Map<bigint, boolean>, t?: readonly bigint[]) => void }).onSceneChange
      act(() => sceneChange()(new Map(), [5n]))
      const copy = 'Smooth 2 on Vase is off for now: the shape grew too dense for it. Lower the level or simplify the shape.'
      expect(screen.getAllByText(copy)).toHaveLength(1)
      act(() => sceneChange()(new Map(), [5n]))
      expect(screen.getAllByText(copy)).toHaveLength(1)
      // A commit that touched nothing smoothed adds nothing.
      act(() => sceneChange()(new Map(), [6n]))
      expect(screen.getAllByText(copy)).toHaveLength(1)
      // A full refresh (no touched hint) reads nothing per object.
      const levelCalls = vi.mocked(m.smooth_level as (id: bigint) => number).mock.calls.length
      act(() => sceneChange()(new Map()))
      expect(vi.mocked(m.smooth_level as (id: bigint) => number).mock.calls.length).toBe(levelCalls)
    } finally {
      Object.assign(m, prior)
    }
  })
})

describe('App — boolean auto-explode failure surfacing (finding 2)', () => {
  beforeEach(() => {
    vi.clearAllMocks()
  })

  it('treats a runBoolean "mutated-failed" result as a committed mutation, not a no-op — it re-derives from the document instead of leaving the stale pre-explode state on screen', async () => {
    // Two plain object operands so Object ▸ Union's gate (canBoolean) opens.
    const priorObjectIds = mockScene.object_ids
    mockScene.object_ids = vi.fn(() => BigUint64Array.from([1n, 2n]))
    // `canUndo` (Edit ▸ Undo's gate) is read directly in App's render body
    // every render — `sceneRef.current?.can_scene_undo() ?? false` — never
    // memoized. The bug this guards against is `handleBoolean` treating
    // `runBoolean`'s failure-after-mutation signal like a bare no-op and
    // skipping `setDocRev` entirely, so nothing downstream ever re-read
    // scene truth (finding 2). If — and only if — `setDocRev` actually
    // fires, App re-renders and this mock is invoked again.
    const priorCanUndo = mockScene.can_scene_undo
    const canUndoMock = vi.fn(() => false)
    mockScene.can_scene_undo = canUndoMock
    try {
      await renderAndLoad()
      act(() => window.__hew_test!.selectObjects(['1', '2']))

      // Populate the (mocked) Viewport's imperative apiRef with a
      // `runBoolean` that reproduces finding 2's exact shape: auto-explode
      // committed real mutations, but the retried boolean still failed.
      const calls = vi.mocked(Viewport).mock.calls
      const { apiRef } = calls[calls.length - 1][0] as unknown as {
        apiRef?: { current: { runBoolean: (op: number, nodes: unknown[]) => unknown } | null }
      }
      act(() => {
        if (apiRef !== undefined) apiRef.current = { runBoolean: vi.fn(() => 'mutated-failed') }
      })

      const callsBeforeClick = canUndoMock.mock.calls.length

      fireEvent.click(screen.getByRole('button', { name: /^object$/i }))
      fireEvent.mouseDown(menubar().getByText('Union'))

      // A re-render happened — `setDocRev` fired, exactly as the success
      // path already did, instead of the failure silently doing nothing.
      expect(canUndoMock.mock.calls.length).toBeGreaterThan(callsBeforeClick)
    } finally {
      mockScene.object_ids = priorObjectIds
      mockScene.can_scene_undo = priorCanUndo
    }
  })

  it('passes every selected operand, in selection order, to runBoolean (three objects open the gate)', async () => {
    const priorObjectIds = mockScene.object_ids
    mockScene.object_ids = vi.fn(() => BigUint64Array.from([1n, 2n, 3n]))
    try {
      await renderAndLoad()
      act(() => window.__hew_test!.selectObjects(['3', '1', '2']))
      const calls = vi.mocked(Viewport).mock.calls
      const { apiRef } = calls[calls.length - 1][0] as unknown as {
        apiRef?: { current: Record<string, unknown> | null }
      }
      const runBoolean = vi.fn(() => null)
      act(() => {
        if (apiRef !== undefined) apiRef.current = { runBoolean, operandTriangles: vi.fn(() => 0) }
      })
      fireEvent.click(screen.getByRole('button', { name: /^object$/i }))
      fireEvent.mouseDown(menubar().getByText('Subtract'))
      expect(runBoolean).toHaveBeenCalledTimes(1)
      expect(runBoolean).toHaveBeenCalledWith(1, [
        { kind: 'object', id: 3n },
        { kind: 'object', id: 1n },
        { kind: 'object', id: 2n },
      ])
    } finally {
      mockScene.object_ids = priorObjectIds
    }
  })

  it('runs a boolean on large operands behind the busy card, painted before the work starts', async () => {
    const priorObjectIds = mockScene.object_ids
    mockScene.object_ids = vi.fn(() => BigUint64Array.from([1n, 2n]))
    try {
      await renderAndLoad()
      act(() => window.__hew_test!.selectObjects(['1', '2']))
      const calls = vi.mocked(Viewport).mock.calls
      const { apiRef } = calls[calls.length - 1][0] as unknown as {
        apiRef?: { current: Record<string, unknown> | null }
      }
      const runBoolean = vi.fn(() => null)
      act(() => {
        if (apiRef !== undefined) apiRef.current = { runBoolean, operandTriangles: vi.fn(() => 480_000) }
      })
      fireEvent.click(screen.getByRole('button', { name: /^object$/i }))
      fireEvent.mouseDown(menubar().getByText('Union'))
      // The card is up and the boolean has not run yet.
      expect(screen.getByText('Combining…')).toBeTruthy()
      expect(screen.getByText('This can take a while on a large object.')).toBeTruthy()
      expect(runBoolean).not.toHaveBeenCalled()
      // A second Union while the card paints is ignored.
      fireEvent.click(screen.getByRole('button', { name: /^object$/i }))
      fireEvent.mouseDown(menubar().getByText('Union'))
      await waitFor(() => expect(runBoolean).toHaveBeenCalledTimes(1))
      await new Promise((r) => setTimeout(r, 100))
      expect(runBoolean).toHaveBeenCalledTimes(1)
      await waitFor(() => expect(screen.queryByText('Combining…')).toBeNull())
    } finally {
      mockScene.object_ids = priorObjectIds
    }
  })
})

describe('App — session-stack menu gating (docs/design/group-session.md)', () => {
  // Matches every other top-level describe block's own reset (e.g. the
  // Section Plane block above): without it, `vi.mocked(Viewport).mock.calls`
  // accumulates across the whole file.
  beforeEach(() => {
    vi.clearAllMocks()
  })

  /** The `onSessionChange` callback and the (mutable) `apiRef` App handed
   *  the (mocked) Viewport on its last render — mirrors the Section Plane
   *  block's `latestViewportProps`. The real Viewport calls this whenever
   *  the session stack changes; the mock does neither, so the test drives
   *  it by hand. */
  function latestViewportProps(): {
    onSessionChange?: (frames: { node: { kind: string; id: bigint }; label: string }[]) => void
    apiRef?: { current: { runGroup: (nodes: unknown[]) => unknown } | null }
  } {
    const calls = vi.mocked(Viewport).mock.calls
    return calls[calls.length - 1][0] as never
  }

  /** Open the Edit menu — a no-op if it's already open. `MenuItem`'s
   *  `withClose` wrapper only closes the dropdown on an ENABLED item's
   *  click (its `onClick` fires); a disabled item's `onMouseDown` never
   *  calls `onClick`, so the menu stays open after probing one — clicking
   *  the "Edit" trigger again would TOGGLE it closed instead of leaving it
   *  open, breaking a second probe in the same test. Checking for "Group"
   *  first (present iff the Edit menu is open) makes opening idempotent
   *  regardless of which path the previous probe took. */
  function openEditMenu(): void {
    if (menubar().queryByText('Group') === null) {
      fireEvent.click(screen.getByRole('button', { name: /^object$/i }))
    }
  }

  it('Edit > Group stays enabled while only a GROUP frame is open — its product folds into the group at close', async () => {
    const priorObjectIds = mockScene.object_ids
    mockScene.object_ids = vi.fn(() => BigUint64Array.from([1n, 2n]))
    try {
      await renderAndLoad()

      const { apiRef, onSessionChange } = latestViewportProps()
      const runGroup = vi.fn(() => 99n)
      act(() => {
        if (apiRef !== undefined) apiRef.current = { runGroup }
        onSessionChange?.([{ node: { kind: 'group', id: 50n }, label: 'Group 1' }])
      })
      // Select AFTER the session opens: `handleSessionChange` clears the
      // selection on every innermost-frame identity change (design: opening
      // a session on B while some OTHER node was selected must not leave a
      // stale, out-of-scope selection lighting up commands), so selecting
      // first would be wiped out by the session-open itself.
      act(() => window.__hew_test!.selectObjects(['1', '2']))

      openEditMenu()
      fireEvent.mouseDown(menubar().getByText('Group'))
      expect(runGroup).toHaveBeenCalledTimes(1)
    } finally {
      mockScene.object_ids = priorObjectIds
    }
  })

  it('Edit > Group disables once the INNERMOST frame is a COMPONENT — the kernel refuses ExplodeSessionScope for it', async () => {
    const priorObjectIds = mockScene.object_ids
    mockScene.object_ids = vi.fn(() => BigUint64Array.from([1n, 2n]))
    try {
      await renderAndLoad()

      const { apiRef, onSessionChange } = latestViewportProps()
      const runGroup = vi.fn(() => 99n)
      act(() => {
        if (apiRef !== undefined) apiRef.current = { runGroup }
        onSessionChange?.([{ node: { kind: 'instance', id: 60n }, label: 'Box' }])
      })
      act(() => window.__hew_test!.selectObjects(['1', '2']))

      openEditMenu()
      fireEvent.mouseDown(menubar().getByText('Group'))
      // The disabled item's own onMouseDown never calls onClick — runGroup
      // must never be reached.
      expect(runGroup).not.toHaveBeenCalled()
    } finally {
      mockScene.object_ids = priorObjectIds
    }
  })

  it('re-enables Edit > Group once the component frame closes back to a group-only stack (resync, not a one-shot latch)', async () => {
    const priorObjectIds = mockScene.object_ids
    mockScene.object_ids = vi.fn(() => BigUint64Array.from([1n, 2n]))
    try {
      await renderAndLoad()

      const { apiRef, onSessionChange } = latestViewportProps()
      const runGroup = vi.fn(() => 99n)
      act(() => {
        if (apiRef !== undefined) apiRef.current = { runGroup }
        // Nested stack: an outer group with a component frame innermost.
        onSessionChange?.([
          { node: { kind: 'group', id: 50n }, label: 'Group 1' },
          { node: { kind: 'instance', id: 60n }, label: 'Box' },
        ])
      })
      act(() => window.__hew_test!.selectObjects(['1', '2']))
      openEditMenu()
      fireEvent.mouseDown(menubar().getByText('Group'))
      expect(runGroup).not.toHaveBeenCalled()

      // The component frame closes — back to a group-only stack.
      act(() => {
        onSessionChange?.([{ node: { kind: 'group', id: 50n }, label: 'Group 1' }])
      })
      // Re-select (the innermost frame's identity changed, which clears the
      // selection — design: `handleSessionChange` clears on every innermost
      // identity change) before re-checking the gate.
      act(() => window.__hew_test!.selectObjects(['1', '2']))
      openEditMenu()
      fireEvent.mouseDown(menubar().getByText('Group'))
      expect(runGroup).toHaveBeenCalledTimes(1)
    } finally {
      mockScene.object_ids = priorObjectIds
    }
  })
})

describe('App — enterNode entry convergence (adversarial-review finding 1)', () => {
  beforeEach(() => {
    vi.clearAllMocks()
    // jsdom does not implement scrollIntoView; DocumentTree calls it on the
    // selected row's mount effect (see panels/scenePanels.test.tsx's own
    // polyfill for the same gap).
    Element.prototype.scrollIntoView = vi.fn()
  })

  /** Mirrors the session-stack menu-gating block's own helper. */
  function latestViewportProps(): {
    onSessionChange?: (frames: { node: { kind: string; id: bigint }; label: string }[]) => void
    apiRef?: { current: Record<string, unknown> | null }
  } {
    const calls = vi.mocked(Viewport).mock.calls
    return calls[calls.length - 1][0] as never
  }

  it('repro (a): double-clicking a session MEMBER row keeps the open session open and pushes the member as an object context, instead of closing the session', async () => {
    await renderAndLoad()
    const { apiRef, onSessionChange } = latestViewportProps()
    const runCloseInnermostSession = vi.fn(() => true)
    const runOpenGroupSession = vi.fn(() => ({ ok: true }))
    const runOpenExplodeSessionOrFallback = vi.fn()
    act(() => {
      if (apiRef !== undefined) {
        apiRef.current = {
          // The group's session is open — its only member (object 1) has
          // had its parent link erased by the ungroup posture, so
          // `scene.node_parent` (the mock's default) reports it as a bare
          // top-level object with no ancestor: exactly the state that used
          // to fool `enterNode`'s walk into reading it as "outside every
          // open frame."
          sessionStack: () => [{ kind: 'group', id: 50n }],
          sessionMembers: () => [{ kind: 'object', id: 1n }],
          hasArmedGesture: () => false,
          runCloseInnermostSession,
          runOpenGroupSession,
          runOpenExplodeSessionOrFallback,
        }
      }
      onSessionChange?.([{ node: { kind: 'group', id: 50n }, label: 'Group 1' }])
    })

    // The session-member row nests under the group's synthetic header,
    // labeled positionally ("Object 1" — the group's only, unnamed member).
    fireEvent.doubleClick(screen.getByText('Object 1'))

    // The bug this fixes closed the WHOLE stack (reading the member's
    // parent-erased chain as "outside every open frame") before re-homing
    // the object at the top level. Fixed: the session stays open — no close
    // call at all — and the member is pushed as a plain object context.
    expect(runCloseInnermostSession).not.toHaveBeenCalled()
    expect(runOpenGroupSession).not.toHaveBeenCalled()
    expect(runOpenExplodeSessionOrFallback).not.toHaveBeenCalled()
    expect(window.__hew_test!.getSelection()).toEqual([{ kind: 'object', id: '1' }])
  })

  it('repro (b): double-clicking a nested member GROUP mid-session opens its session directly, without closing the outer frame first', async () => {
    await renderAndLoad()
    const { apiRef, onSessionChange } = latestViewportProps()
    const runCloseInnermostSession = vi.fn(() => true)
    const runOpenGroupSession = vi.fn(() => ({ ok: true }))
    const runOpenExplodeSessionOrFallback = vi.fn()
    act(() => {
      if (apiRef !== undefined) {
        apiRef.current = {
          // Group G (id 50) is open; nested group H (id 70) is one of its
          // live top-level members now (not yet opened itself) — H's OWN
          // parent link (originally G) was erased the same way, so
          // `node_parent` reports it with no ancestor either.
          sessionStack: () => [{ kind: 'group', id: 50n }],
          sessionMembers: () => [{ kind: 'group', id: 70n }],
          hasArmedGesture: () => false,
          runCloseInnermostSession,
          runOpenGroupSession,
          runOpenExplodeSessionOrFallback,
        }
      }
      // A distinct label for G's own session-frame header row, so its text
      // can't collide with H's positional member-row label below.
      onSessionChange?.([{ node: { kind: 'group', id: 50n }, label: 'Group G' }])
    })

    // H's positional label as G's sole, unnamed member: "Group 1".
    fireEvent.doubleClick(screen.getByText('Group 1'))

    // The bug this fixes closed G first (reading H's parent-erased chain as
    // "outside every open frame"), then tried to open H — hitting the
    // kernel's `ExplodeSessionNestedGroup` refusal for a session opened on
    // a target that's no longer top-level. Fixed: G is never closed, and H
    // opens directly on top of it.
    expect(runCloseInnermostSession).not.toHaveBeenCalled()
    expect(runOpenGroupSession).toHaveBeenCalledWith(70n)
    expect(runOpenExplodeSessionOrFallback).not.toHaveBeenCalled()
  })

  it('a target genuinely outside the open session still closes the whole stack (unchanged fallback behavior)', async () => {
    const priorTopLevel = mockScene.top_level_nodes
    // An unrelated top-level group (id 90), disjoint from the open session
    // (id 50) and not among its members — the walked chain's root (the
    // group itself) matches none of `sessionMembers()`.
    mockScene.top_level_nodes = () => [{ kind: 'group', id: 90n }]
    try {
      await renderAndLoad()
      const { apiRef, onSessionChange } = latestViewportProps()
      const runCloseInnermostSession = vi.fn(() => true)
      const runOpenGroupSession = vi.fn(() => ({ ok: true }))
      act(() => {
        if (apiRef !== undefined) {
          apiRef.current = {
            sessionStack: () => [{ kind: 'group', id: 50n }],
            sessionMembers: () => [{ kind: 'object', id: 1n }],
            hasArmedGesture: () => false,
            runCloseInnermostSession,
            runOpenGroupSession,
            runOpenExplodeSessionOrFallback: vi.fn(),
          }
        }
        // A distinct label for the OPEN frame's header row, so it can't
        // collide with the unrelated top-level group's own positional
        // "Group 1" label below.
        onSessionChange?.([{ node: { kind: 'group', id: 50n }, label: 'Open Group' }])
      })

      // The unrelated top-level group's positional label — rendered
      // undimmed on the path per design, but its walked chain root (itself)
      // matches none of the open session's members.
      fireEvent.doubleClick(screen.getByText('Group 1'))

      expect(runCloseInnermostSession).toHaveBeenCalledTimes(1)
    } finally {
      mockScene.top_level_nodes = priorTopLevel
    }
  })

  it('finding 3: an armed tool gesture makes enterNode a silent no-op, even for a session member', async () => {
    await renderAndLoad()
    const { apiRef, onSessionChange } = latestViewportProps()
    const runCloseInnermostSession = vi.fn(() => true)
    act(() => {
      if (apiRef !== undefined) {
        apiRef.current = {
          sessionStack: () => [{ kind: 'group', id: 50n }],
          sessionMembers: () => [{ kind: 'object', id: 1n }],
          hasArmedGesture: () => true,
          runCloseInnermostSession,
          runOpenGroupSession: vi.fn(() => ({ ok: true })),
          runOpenExplodeSessionOrFallback: vi.fn(),
        }
      }
      onSessionChange?.([{ node: { kind: 'group', id: 50n }, label: 'Group 1' }])
    })

    fireEvent.doubleClick(screen.getByText('Object 1'))

    // No close, no open, no selection change — matches Escape's own
    // refusal posture while a gesture is armed (silently ignored).
    expect(runCloseInnermostSession).not.toHaveBeenCalled()
    expect(window.__hew_test!.getSelection()).toEqual([])
  })
})

describe('App — a dragged held Line chain settles before a context change (duplicate-draw-twin)', () => {
  beforeEach(() => {
    vi.clearAllMocks()
    Element.prototype.scrollIntoView = vi.fn()
  })

  const rayAt = (x: number, y: number): Ray => ({ origin: [x, y, 5], direction: [0, 0, -1] })
  const groundSnap = (x: number, y: number): Snap => ({ x, y, z: 0, kind: 'ground' })
  const px = (x: number, y: number): [number, number] => [100 + x * 100, 100 + y * 100]

  function latestViewportProps(): {
    onSessionChange?: (frames: { node: { kind: string; id: bigint }; label: string }[]) => void
    apiRef?: { current: Record<string, unknown> | null }
  } {
    const calls = vi.mocked(Viewport).mock.calls
    return calls[calls.length - 1][0] as never
  }

  /** A real LineTool over a draft mock whose history generation moves on every
   *  draft_end that records something (a flagged twin moves it; a held draw does not). */
  function makeLine(onTwin: () => void) {
    const dm = draftMock()
    let gen = 1n
    let twin = false
    const scene = {
      axes: vi.fn(() => new Float64Array([0, 0, 0, 1, 0, 0, 0, 1, 0, 0, 0, 1])),
      pick_face: vi.fn(() => undefined),
      pick_sketch: vi.fn(() => undefined),
      sketch_plane: vi.fn(() => new Float64Array([0, 0, 0, 0, 0, 1])),
      node_parent: vi.fn(() => undefined),
      ...dm.members,
      history_generation: vi.fn(() => gen),
      draft_twin_if_unchanged: vi.fn((d: bigint) => { twin = true; onTwin(); dm.members.draft_twin_if_unchanged(d) }),
      draft_end: vi.fn((d: bigint) => {
        const r = dm.members.draft_end(d)
        if (twin) gen += 1n // every other draw retraces an existing edge: nothing recorded
        twin = false
        return r
      }),
      scene_undo: vi.fn(() => { gen += 1n; return { free: vi.fn() } }),
      scene_redo: vi.fn(() => { gen += 1n; return { free: vi.fn() } }),
      clear_transient_segments: vi.fn(),
      add_transient_segment: vi.fn(),
    }
    const tool = new LineTool(scene as never, new THREE.Group(), vi.fn(), vi.fn(), vi.fn(), vi.fn())
    return { tool, scene, log: dm.log }
  }

  const moveTo = (gate: DragCommitGate, tool: LineTool, x: number, y: number) => {
    tool.onPointerMove(groundSnap(x, y), rayAt(x, y))
    const [sx, sy] = px(x, y)
    tool.onPointerScreenMove(sx, sy)
    gate.move(1, sx, sy)
  }

  /** Press at a, drag through the midpoint, release at b: the draw retraces an
   *  existing edge, so the chain is held. The pointer then stays where it is. */
  function dragHeldLine(tool: LineTool, a: [number, number], b: [number, number]) {
    const gate = new DragCommitGate()
    moveTo(gate, tool, a[0], a[1])
    const [ax, ay] = px(a[0], a[1])
    gate.press(tool, 1, ax, ay, () => tool.onPointerDown(groundSnap(a[0], a[1]), rayAt(a[0], a[1])))
    moveTo(gate, tool, (a[0] + b[0]) / 2, (a[1] + b[1]) / 2)
    moveTo(gate, tool, b[0], b[1])
    const [bx, by] = px(b[0], b[1])
    gate.release(tool, 1, bx, by, () => tool.onPointerDown(groundSnap(b[0], b[1]), rayAt(b[0], b[1])))
    return gate
  }

  /** Install a viewport api whose gesture methods are the real tool's. The
   *  settle method (`settleForContextChange`) is optional on the Tool contract
   *  and absent today, so nothing is settled and every flush assertion fails. */
  function installApi(tool: LineTool, sessionStack: { kind: string; id: bigint }[], runClose: () => boolean) {
    const { apiRef, onSessionChange } = latestViewportProps()
    const settle = (tool as unknown as { settleForContextChange?: () => boolean }).settleForContextChange
    act(() => {
      if (apiRef !== undefined) {
        apiRef.current = {
          sessionStack: () => sessionStack,
          sessionMembers: () => [{ kind: 'object', id: 1n }],
          hasArmedGesture: () => tool.hasArmedGesture(),
          settleForContextChange: () => settle?.call(tool) ?? false,
          runCloseInnermostSession: runClose,
          runOpenGroupSession: vi.fn(() => ({ ok: true })),
          runOpenExplodeSessionOrFallback: vi.fn(),
        }
      }
      onSessionChange?.(sessionStack.map((n, i) => ({ node: n, label: sessionStack.length === 1 ? 'Group 1' : i === 0 ? 'Outer Group' : 'Inner Group' })))
    })
  }

  const modelCrumb = () =>
    screen.getAllByRole('button', { name: 'Model' }).find((b) => b.dataset.testid !== 'selection-path-crumb') as HTMLElement

  function setup(frames: number) {
    const probe = { closeCalls: 0, selectionAtTwin: null as unknown, closesAtTwin: -1, twinCalls: 0 }
    const { tool } = makeLine(() => {
      probe.twinCalls += 1
      probe.closesAtTwin = probe.closeCalls
      probe.selectionAtTwin = window.__hew_test!.getSelection()
    })
    const runClose = vi.fn(() => { probe.closeCalls += 1; return true })
    const stack = frames === 2 ? [{ kind: 'group', id: 50n }, { kind: 'group', id: 60n }] : [{ kind: 'group', id: 50n }]
    return { tool, probe, runClose, stack }
  }

  it('a breadcrumb click flushes the twin first, in the open context, then closes it', async () => {
    await renderAndLoad()
    const { tool, probe, runClose, stack } = setup(2)
    installApi(tool, stack, runClose)
    dragHeldLine(tool, [0, 0], [1, 0])
    expect(tool.hasArmedGesture()).toBe(true) // the held, dragged chain reads as armed

    fireEvent.click(screen.getByRole('button', { name: 'Outer Group' }))

    expect(probe.twinCalls).toBe(1)
    expect(probe.closesAtTwin).toBe(0) // no frame had closed when the twin was flagged
    expect(runClose).toHaveBeenCalled() // and the context change then happened
    expect(tool.hasArmedGesture()).toBe(false)
  })

  it('exit to Model flushes the twin first, in the open context, then closes it', async () => {
    await renderAndLoad()
    const { tool, probe, runClose, stack } = setup(1)
    installApi(tool, stack, runClose)
    dragHeldLine(tool, [0, 0], [1, 0])
    expect(tool.hasArmedGesture()).toBe(true)

    fireEvent.click(modelCrumb())

    expect(probe.twinCalls).toBe(1)
    expect(probe.closesAtTwin).toBe(0)
    expect(runClose).toHaveBeenCalledTimes(1)
  })

  it('enterNode on another node flushes the twin first, then enters', async () => {
    await renderAndLoad()
    const { tool, probe, runClose, stack } = setup(1)
    installApi(tool, stack, runClose)
    dragHeldLine(tool, [0, 0], [1, 0])
    expect(tool.hasArmedGesture()).toBe(true)

    fireEvent.doubleClick(screen.getByText('Object 1'))

    expect(probe.twinCalls).toBe(1)
    expect(probe.selectionAtTwin).toEqual([]) // the entry had not happened yet
    expect(window.__hew_test!.getSelection()).toEqual([{ kind: 'object', id: '1' }])
  })

  it('an anchored click-click chain is not settled: all three entries still stop', async () => {
    await renderAndLoad()
    const { tool, probe, runClose, stack } = setup(2)
    installApi(tool, stack, runClose)
    tool.onPointerMove(groundSnap(0, 0), rayAt(0, 0))
    tool.onPointerDown(groundSnap(0, 0), rayAt(0, 0)) // anchored, mid-chain
    expect(tool.hasArmedGesture()).toBe(true)

    fireEvent.click(screen.getByRole('button', { name: 'Outer Group' }))
    fireEvent.click(modelCrumb())
    fireEvent.doubleClick(screen.getByText('Object 1'))

    expect(runClose).not.toHaveBeenCalled()
    expect(probe.twinCalls).toBe(0)
    expect(window.__hew_test!.getSelection()).toEqual([])
    expect(tool.hasArmedGesture()).toBe(true)
  })

  it('with an idle plane lock, a breadcrumb click settles the held chain once, the context stays, and a later move adds no twin', async () => {
    await renderAndLoad()
    const { tool, probe, runClose, stack } = setup(2)
    installApi(tool, stack, runClose)
    tool.onKey({ key: 'ArrowUp' } as KeyboardEvent) // an idle plane lock, set before the drag
    const gate = dragHeldLine(tool, [0, 0], [1, 0])
    expect(tool.hasArmedGesture()).toBe(true) // the held chain and the lock both read as armed

    fireEvent.click(screen.getByRole('button', { name: 'Outer Group' }))

    expect(probe.twinCalls).toBe(1) // the held chain was flagged, once, in the open context
    expect(runClose).not.toHaveBeenCalled() // the lock still refuses the context change
    expect(tool.hasArmedGesture()).toBe(true) // the lock keeps the tool armed

    moveTo(gate, tool, 2, 0)
    expect(probe.twinCalls).toBe(1) // a later pointer move adds no second twin
  })

  it('a no-op crumb click on the current context does nothing; the next pointer move still ends the chain with its twin', async () => {
    await renderAndLoad()
    const { tool, probe, runClose, stack } = setup(2)
    installApi(tool, stack, runClose)
    dragHeldLine(tool, [0, 0], [1, 0])
    expect(tool.hasArmedGesture()).toBe(true)
    const selectionBefore = window.__hew_test!.getSelection()

    // The innermost frame's own crumb: frameClickAction reads it as a no-op.
    fireEvent.click(screen.getAllByTestId('selection-path-crumb').find((c) => c.title === 'Inner Group') as HTMLElement)

    // A no-op click is a no-op: it does not settle the chain.
    expect(probe.twinCalls).toBe(0)
    expect(runClose).not.toHaveBeenCalled() // no session closed
    expect(tool.hasArmedGesture()).toBe(true)
    expect(window.__hew_test!.getSelection()).toEqual(selectionBefore)
  })
})

describe('sameSessionStackIdentity (adversarial-review finding 5 helper)', () => {
  it('true for two empty stacks', () => {
    expect(sameSessionStackIdentity([], [])).toBe(true)
  })

  it('false when lengths differ', () => {
    expect(sameSessionStackIdentity([{ node: { kind: 'group', id: 1n } }], [])).toBe(false)
  })

  it('false when any frame identity differs, even deep in the stack', () => {
    const a = [{ node: { kind: 'group' as const, id: 1n } }, { node: { kind: 'group' as const, id: 2n } }]
    const b = [{ node: { kind: 'group' as const, id: 1n } }, { node: { kind: 'group' as const, id: 3n } }]
    expect(sameSessionStackIdentity(a, b)).toBe(false)
  })

  it('true for the same frame identities, ignoring an unrelated label field', () => {
    const a = [{ node: { kind: 'instance' as const, id: 9n }, label: 'Box' }]
    const b = [{ node: { kind: 'instance' as const, id: 9n }, label: 'Box (renamed)' }]
    expect(sameSessionStackIdentity(a, b)).toBe(true)
  })
})

describe('App — Tape Measure rescale confirmation invalidation (adversarial-review finding 5)', () => {
  beforeEach(() => {
    vi.clearAllMocks()
  })

  function latestViewportProps(): {
    onSessionChange?: (frames: { node: { kind: string; id: bigint }; label: string }[]) => void
    onRescaleArmed?: (info: { currentDistance: number; typedDistance: number; factor: number; anchor: [number, number, number] }) => void
    apiRef?: { current: Record<string, unknown> | null }
  } {
    const calls = vi.mocked(Viewport).mock.calls
    return calls[calls.length - 1][0] as never
  }

  it('any session-stack change while the dialog is pending cancels it instead of leaving it armed against a stale scope', async () => {
    await renderAndLoad()
    const { apiRef, onSessionChange } = latestViewportProps()
    const cancelPendingRescale = vi.fn()
    const confirmPendingRescale = vi.fn()
    act(() => {
      if (apiRef !== undefined) {
        apiRef.current = {
          sessionStack: () => [{ kind: 'group', id: 50n }],
          hasArmedGesture: () => false,
          cancelPendingRescale,
          confirmPendingRescale,
          runCloseInnermostSession: vi.fn(() => true),
        }
      }
      // Arm inside a group session — the dialog captures its innermost
      // frame (group 50) as the scoped-rescale target.
      onSessionChange?.([{ node: { kind: 'group', id: 50n }, label: 'Group 1' }])
    })
    // Re-fetch: `handleRescaleArmed`'s `[sessionStack]` dep means Viewport
    // re-rendered with a FRESH `onRescaleArmed` closure after the state
    // update above — the one destructured before it read the pre-open
    // (empty) `sessionStack` and would arm the whole-model, unscoped path.
    act(() => {
      latestViewportProps().onRescaleArmed?.({ currentDistance: 1, typedDistance: 2, factor: 2, anchor: [0, 0, 0] })
    })
    expect(screen.getByRole('dialog', { name: 'Resize Group 1' })).toBeTruthy()

    // The stack changes while the dialog is still up — e.g. Ctrl/Cmd+Z
    // popped the group session (still live behind the modal). ANY change,
    // not just the innermost frame's identity, must invalidate the arm.
    act(() => {
      onSessionChange?.([])
    })

    expect(cancelPendingRescale).toHaveBeenCalledTimes(1)
    expect(confirmPendingRescale).not.toHaveBeenCalled()
    expect(screen.queryByRole('dialog')).toBeNull()
  })

  it('a session-stack refresh that leaves every frame identity unchanged does NOT cancel the pending dialog', async () => {
    await renderAndLoad()
    const { apiRef, onSessionChange } = latestViewportProps()
    const cancelPendingRescale = vi.fn()
    act(() => {
      if (apiRef !== undefined) {
        apiRef.current = {
          sessionStack: () => [{ kind: 'group', id: 50n }],
          hasArmedGesture: () => false,
          cancelPendingRescale,
          confirmPendingRescale: vi.fn(),
          runCloseInnermostSession: vi.fn(() => true),
        }
      }
      onSessionChange?.([{ node: { kind: 'group', id: 50n }, label: 'Group 1' }])
    })
    act(() => {
      latestViewportProps().onRescaleArmed?.({ currentDistance: 1, typedDistance: 2, factor: 2, anchor: [0, 0, 0] })
    })
    expect(screen.getByRole('dialog', { name: 'Resize Group 1' })).toBeTruthy()

    // A same-identity re-push (e.g. a mid-session fold-in re-deriving the
    // same one-frame stack, unrelated to the dialog) must leave it alone.
    act(() => {
      onSessionChange?.([{ node: { kind: 'group', id: 50n }, label: 'Group 1' }])
    })

    expect(cancelPendingRescale).not.toHaveBeenCalled()
    expect(screen.getByRole('dialog', { name: 'Resize Group 1' })).toBeTruthy()
  })

  it('Confirm re-checks the live stack and declines instead of applying when it no longer matches the captured scope', async () => {
    await renderAndLoad()
    const { apiRef, onSessionChange } = latestViewportProps()
    const cancelPendingRescale = vi.fn()
    const confirmPendingRescale = vi.fn()
    // A mutable box `sessionStack()` reads live — the dialog's onConfirm
    // handler re-queries this at click time, independent of what
    // `onSessionChange` last pushed.
    let liveStack: { kind: string; id: bigint }[] = [{ kind: 'group', id: 50n }]
    act(() => {
      if (apiRef !== undefined) {
        apiRef.current = {
          sessionStack: () => liveStack,
          hasArmedGesture: () => false,
          cancelPendingRescale,
          confirmPendingRescale,
          runCloseInnermostSession: vi.fn(() => true),
        }
      }
      onSessionChange?.([{ node: { kind: 'group', id: 50n }, label: 'Group 1' }])
    })
    act(() => {
      latestViewportProps().onRescaleArmed?.({ currentDistance: 1, typedDistance: 2, factor: 2, anchor: [0, 0, 0] })
    })
    const dialog = screen.getByRole('dialog', { name: 'Resize Group 1' })
    expect(dialog).toBeTruthy()

    // The live stack diverges WITHOUT an intervening `onSessionChange` push
    // (the belt-and-suspenders scenario this re-check exists for).
    liveStack = [{ kind: 'group', id: 99n }]

    fireEvent.click(within(dialog).getByRole('button', { name: /resize/i }))

    expect(confirmPendingRescale).not.toHaveBeenCalled()
    expect(cancelPendingRescale).toHaveBeenCalledTimes(1)
  })
})

describe('App — Tape Measure and the host', () => {
  beforeEach(() => {
    vi.clearAllMocks()
  })

  function latestViewportProps(): {
    onRescaleArmed?: (info: { currentDistance: number; typedDistance: number; factor: number; anchor: [number, number, number] }) => void
    onRescaleDismissed?: () => void
    onGuidePlaced?: () => void
    apiRef?: { current: Record<string, unknown> | null }
  } {
    const calls = vi.mocked(Viewport).mock.calls
    return calls[calls.length - 1][0] as never
  }

  it('closes the resize dialog when the tool drops the request', async () => {
    await renderAndLoad()
    act(() => {
      latestViewportProps().onRescaleArmed?.({ currentDistance: 1, typedDistance: 2, factor: 2, anchor: [0, 0, 0] })
    })
    expect(screen.getByRole('dialog')).toBeTruthy()
    act(() => { latestViewportProps().onRescaleDismissed?.() })
    expect(screen.queryByRole('dialog')).toBeNull()
  })

  it('turns hidden guides back on when a guide is placed', async () => {
    await renderAndLoad()
    const { apiRef } = latestViewportProps()
    const setGuidesVisible = vi.fn()
    act(() => {
      if (apiRef !== undefined) {
        apiRef.current = { sessionStack: () => [], hasArmedGesture: () => false, setGuidesVisible }
      }
    })
    fireEvent.click(screen.getByRole('button', { name: 'View' }))
    fireEvent.mouseDown(screen.getByText('Guides'))
    expect(setGuidesVisible).toHaveBeenLastCalledWith(false)
    act(() => { latestViewportProps().onGuidePlaced?.() })
    expect(setGuidesVisible).toHaveBeenLastCalledWith(true)
  })
})

describe('App — handleSessionChange selection ordering (adversarial-review finding 4)', () => {
  beforeEach(() => {
    vi.clearAllMocks()
    Element.prototype.scrollIntoView = vi.fn()
  })

  function latestViewportProps(): {
    onSessionChange?: (frames: { node: { kind: string; id: bigint }; label: string }[]) => void
    apiRef?: { current: Record<string, unknown> | null }
  } {
    const calls = vi.mocked(Viewport).mock.calls
    return calls[calls.length - 1][0] as never
  }

  it('enterNode opening a session (which fires onSessionChange synchronously, clearing the selection) ends with nothing selected, not the opened group', async () => {
    const priorTopLevel = mockScene.top_level_nodes
    mockScene.top_level_nodes = () => [{ kind: 'group', id: 50n }]
    try {
      await renderAndLoad()
      const { apiRef } = latestViewportProps()
      // A prior selection that must NOT survive the session opening —
      // `handleSessionChange`'s own clear-on-innermost-change contract.
      act(() => window.__hew_test!.selectObjects(['7']))
      expect(window.__hew_test!.getSelection()).toEqual([{ kind: 'object', id: '7' }])

      act(() => {
        if (apiRef !== undefined) {
          apiRef.current = {
            sessionStack: () => [],
            sessionMembers: () => null,
            hasArmedGesture: () => false,
            runCloseInnermostSession: vi.fn(() => true),
            // Mirrors the real Viewport: opening the session fires
            // `onSessionChange` SYNCHRONOUSLY, inside this very call —
            // exactly the reentrant ordering the old `setSessionStack`
            // updater-based clear used to lose to `enterNode`'s own
            // trailing `setSelectedIds([target])`.
            runOpenGroupSession: (id: bigint) => {
              latestViewportProps().onSessionChange?.([{ node: { kind: 'group', id }, label: 'Group 1' }])
              return { ok: true }
            },
            runOpenExplodeSessionOrFallback: vi.fn(),
          }
        }
      })

      fireEvent.doubleClick(screen.getByText('Group 1'))

      // The opened group's contents replaced it, so neither it nor the prior
      // selection stays selected.
      expect(window.__hew_test!.getSelection()).toEqual([])
    } finally {
      mockScene.top_level_nodes = priorTopLevel
    }
  })
})

describe('App — armed-gesture guard on breadcrumb close paths (adversarial-review finding 3)', () => {
  beforeEach(() => {
    vi.clearAllMocks()
    Element.prototype.scrollIntoView = vi.fn()
  })

  function latestViewportProps(): {
    onSessionChange?: (frames: { node: { kind: string; id: bigint }; label: string }[]) => void
    apiRef?: { current: Record<string, unknown> | null }
  } {
    const calls = vi.mocked(Viewport).mock.calls
    return calls[calls.length - 1][0] as never
  }

  it('a non-root crumb spanning a session-close is a no-op while a gesture is armed, and works once it is not', async () => {
    await renderAndLoad()
    const { apiRef, onSessionChange } = latestViewportProps()
    const runCloseInnermostSession = vi.fn(() => true)
    let armed = true
    act(() => {
      if (apiRef !== undefined) {
        apiRef.current = {
          sessionStack: () => [{ kind: 'group', id: 50n }, { kind: 'group', id: 60n }],
          sessionMembers: () => null,
          hasArmedGesture: () => armed,
          runCloseInnermostSession,
          runOpenGroupSession: vi.fn(() => ({ ok: true })),
          runOpenExplodeSessionOrFallback: vi.fn(),
        }
      }
      // Two nested group frames — the outer's own crumb (depth 0) is not
      // the terminal breadcrumb entry, so it renders as a clickable button.
      onSessionChange?.([
        { node: { kind: 'group', id: 50n }, label: 'Outer Group' },
        { node: { kind: 'group', id: 60n }, label: 'Inner Group' },
      ])
    })

    fireEvent.click(screen.getByRole('button', { name: 'Outer Group' }))
    expect(runCloseInnermostSession).not.toHaveBeenCalled()

    armed = false
    fireEvent.click(screen.getByRole('button', { name: 'Outer Group' }))
    expect(runCloseInnermostSession).toHaveBeenCalledTimes(1)
  })

  it('the root "Model" crumb (handleExitToModel) is a no-op while a gesture is armed, and works once it is not', async () => {
    await renderAndLoad()
    const { apiRef, onSessionChange } = latestViewportProps()
    const runCloseInnermostSession = vi.fn(() => true)
    let armed = true
    act(() => {
      if (apiRef !== undefined) {
        apiRef.current = {
          sessionStack: () => [{ kind: 'group', id: 50n }],
          sessionMembers: () => null,
          hasArmedGesture: () => armed,
          runCloseInnermostSession,
          runOpenGroupSession: vi.fn(() => ({ ok: true })),
          runOpenExplodeSessionOrFallback: vi.fn(),
        }
      }
      onSessionChange?.([{ node: { kind: 'group', id: 50n }, label: 'Group 1' }])
    })

    // Two `Model` buttons now: the Outliner's breadcrumb and the viewport
    // selection-path strip's root crumb. Both reach `handleExitToModel`.
    const [outlinerModel, stripModel] = ['not-strip', 'strip'].map((which) =>
      screen.getAllByRole('button', { name: 'Model' }).find(
        (b) => (b.dataset.testid === 'selection-path-crumb') === (which === 'strip'),
      ) as HTMLElement,
    )

    fireEvent.click(outlinerModel)
    fireEvent.click(stripModel)
    expect(runCloseInnermostSession).not.toHaveBeenCalled()

    armed = false
    fireEvent.click(outlinerModel)
    expect(runCloseInnermostSession).toHaveBeenCalledTimes(1)
    fireEvent.click(stripModel)
    expect(runCloseInnermostSession).toHaveBeenCalledTimes(2)
  })
})

describe('App — View > Section Cut menu state (D3, section-plane-polish)', () => {
  // Matches every other top-level describe block in this file (e.g. `App —
  // loaded state` above): without its own reset, `vi.mocked(Viewport).mock.calls`
  // accumulates across the WHOLE file, so `latestViewportProps()` below could
  // read a call from an earlier, unrelated test (adversarial-review finding —
  // flagged as a plausible flake source, not reproduced, fixed defensively).
  beforeEach(() => {
    vi.clearAllMocks()
  })

  /** Section-state shape `Viewport.getSectionState()` returns. */
  type SectionState = { origin: [number, number, number]; normal: [number, number, number]; active: boolean } | null

  /** The `onSectionChanged` callback and the (mutable) `apiRef` App handed
   * the (mocked) Viewport on its last render — mirrors `latestOnToast`'s
   * pattern. The real Viewport populates `apiRef.current` imperatively and
   * calls `onSectionChanged` whenever the section's existence/active state
   * actually changes; the mock does neither, so tests drive both by hand to
   * exercise App's re-derive-from-truth wiring (not a shadow boolean). */
  function latestViewportProps(): {
    onSectionChanged?: () => void
    apiRef?: { current: { getSectionState: () => SectionState; toggleSectionActive?: () => void } | null }
  } {
    const calls = vi.mocked(Viewport).mock.calls
    return calls[calls.length - 1][0] as never
  }

  /** Simulate the viewport reporting a new section state and notifying App. */
  function reportSectionState(state: SectionState, extra: { toggleSectionActive?: () => void } = {}) {
    const { onSectionChanged, apiRef } = latestViewportProps()
    act(() => {
      if (apiRef !== undefined) apiRef.current = { getSectionState: () => state, ...extra }
      onSectionChanged?.()
    })
  }

  it('starts unchecked with no section placed', async () => {
    await renderAndLoad()
    fireEvent.click(menubar().getByRole('button', { name: /^view$/i }))
    const el = menubar().getByText('Section Cut')
    expect(el.closest('div')?.textContent).not.toContain('✓')
  })

  it('checks View > Section Cut after the viewport reports an active section', async () => {
    await renderAndLoad()
    reportSectionState({ origin: [0, 0, 0], normal: [0, 0, 1], active: true })
    fireEvent.click(menubar().getByRole('button', { name: /^view$/i }))
    const el = menubar().getByText('Section Cut')
    expect(el.closest('div')?.textContent).toContain('✓')
  })

  it('a section placed but INACTIVE reports unchecked, not checked', async () => {
    await renderAndLoad()
    reportSectionState({ origin: [0, 0, 0], normal: [0, 0, 1], active: false })
    fireEvent.click(menubar().getByRole('button', { name: /^view$/i }))
    const el = menubar().getByText('Section Cut')
    expect(el.closest('div')?.textContent).not.toContain('✓')
  })

  it('clears back to unchecked when the section is deleted', async () => {
    await renderAndLoad()
    reportSectionState({ origin: [0, 0, 0], normal: [0, 0, 1], active: true })
    reportSectionState(null)
    fireEvent.click(menubar().getByRole('button', { name: /^view$/i }))
    const el = menubar().getByText('Section Cut')
    expect(el.closest('div')?.textContent).not.toContain('✓')
  })

  it('View > Section Cut dispatches the SAME toggle-section-active command as before (D3 keeps the action id)', async () => {
    await renderAndLoad()
    const toggleSectionActive = vi.fn()
    reportSectionState({ origin: [0, 0, 0], normal: [0, 0, 1], active: true }, { toggleSectionActive })
    fireEvent.click(menubar().getByRole('button', { name: /^view$/i }))
    fireEvent.mouseDown(menubar().getByText('Section Cut'))
    expect(toggleSectionActive).toHaveBeenCalledOnce()
  })
})

describe('App — View > Reset Axes command (tool-parity §4, finding 1)', () => {
  // Reset Axes used to be a web-only MenuBar item wired to a direct callback
  // prop (`onResetAxes={() => viewportApi.current?.resetAxes()}`) with no
  // 'reset-axes' menuActionRef case and no native-menu counterpart — so it
  // rendered fine but silently did nothing on macOS, whose Tauri shell
  // renders the native menu exclusively and never falls back to this
  // in-app MenuBar. App.tsx now gives it a real command id ('reset-axes')
  // routed through the same menuActionRef switch every other menu command
  // uses; this test drives the WEB path (MenuBar click) end to end and
  // proves it reaches `viewportApi.current.resetAxes()` — the native-menu
  // side of the same path is covered by nativeMenuParity.test.ts's
  // "non-tool commands" suite (main.rs has no JS-visible surface to click).
  beforeEach(() => {
    vi.clearAllMocks()
  })

  it('clicking View > Reset Drawing Axes calls viewportApi.current.resetAxes()', async () => {
    await renderAndLoad()
    const resetAxes = vi.fn()
    const calls = vi.mocked(Viewport).mock.calls
    const { apiRef } = calls[calls.length - 1][0] as { apiRef?: { current: { resetAxes: () => void } | null } }
    act(() => {
      if (apiRef !== undefined) apiRef.current = { resetAxes }
    })
    fireEvent.click(menubar().getByRole('button', { name: /^view$/i }))
    fireEvent.mouseDown(menubar().getByText('Reset Drawing Axes'))
    expect(resetAxes).toHaveBeenCalledOnce()
  })
})

describe('App — site handoff (?handoff=1)', () => {
  const skpReport = {
    container: 'skp2023',
    objects_created: 0,
    lines_added: 0,
    watertight: 0,
    leaky: 0,
    health: { objects: 0, solids: 0, flat_sheets: 0, bent_sheets: 0, cappable: 0, holes: 0, mixed: 0, non_manifold: 0, seam_families: 0 },
    skipped: [],
    textures_missing: [],
    warnings: [],
  }
  const scene = mockScene as unknown as Record<string, unknown>
  const offer = (name: string, size = 2048) => {
    const reply = vi.fn()
    handoff.receive.mockResolvedValueOnce({ host: 'site.example:8443', name, bytes: new Uint8Array(size), reply })
    return reply
  }
  const asHandoffTab = () => {
    handoff.requested = true
    window.history.replaceState(null, '', '/?handoff=1&keep=1')
  }
  const dialog = () => screen.findByRole('dialog', { name: /open this file\?/i })

  beforeEach(() => {
    handoff.requested = false
    handoff.strip.mockReset()
    handoff.receive.mockReset().mockResolvedValue(null)
    scene.open_skp_begin = vi.fn(() => ({ phase: 'done', done: 0, total: 0, report: skpReport }))
    scene.open_skp_step = vi.fn(() => ({ phase: 'done', done: 0, total: 0, report: skpReport }))
  })
  afterEach(() => {
    handoff.requested = false
    window.history.replaceState(null, '', '/')
    delete scene.open_skp_begin
    delete scene.open_skp_step
    mockScene.load = vi.fn()
  })

  it('a handoff tab skips the recovery offer and the welcome screen', async () => {
    asHandoffTab()
    // The site has sent nothing yet: the wait is still open.
    handoff.receive.mockReturnValue(new Promise(() => {}))
    setShowWelcome(true)
    recoveryState.listings = [{ slot: 'web', meta: { version: 1, savedAt: Date.now(), name: 'Crashed Doc', path: null } }]
    await renderAndLoad()
    await waitFor(() => expect(handoff.receive).toHaveBeenCalledTimes(1))
    // Give the recovery check time to have run (it awaits the store).
    await act(async () => { await new Promise((r) => setTimeout(r, 20)) })
    expect(screen.queryByRole('dialog', { name: /recover unsaved document/i })).not.toBeInTheDocument()
    expect(screen.queryByRole('dialog', { name: /welcome to hew/i })).not.toBeInTheDocument()
  })

  it('listens before it strips the parameter (the listener needs it), and strips once', async () => {
    asHandoffTab()
    await renderAndLoad()
    await waitFor(() => expect(handoff.strip).toHaveBeenCalledTimes(1))
    expect(handoff.receive).toHaveBeenCalledTimes(1)
    expect(handoff.receive.mock.invocationCallOrder[0]).toBeLessThan(handoff.strip.mock.invocationCallOrder[0])
  })

  it('with the parameter but no usable handoff, it strips it and boots normally (welcome shows)', async () => {
    window.history.replaceState(null, '', '/?handoff=1')
    setShowWelcome(true)
    await renderAndLoad()
    await screen.findByRole('dialog', { name: /welcome to hew/i })
    expect(handoff.strip).toHaveBeenCalledTimes(1)
    expect(handoff.receive).not.toHaveBeenCalled()
  })

  it('without the parameter it touches nothing', async () => {
    await renderAndLoad()
    await act(async () => { await new Promise((r) => setTimeout(r, 20)) })
    expect(handoff.strip).not.toHaveBeenCalled()
    expect(handoff.receive).not.toHaveBeenCalled()
  })

  it('a timed-out wait leaves an empty editor and no dialog', async () => {
    asHandoffTab()
    await renderAndLoad()
    await waitFor(() => expect(handoff.receive).toHaveBeenCalled())
    await act(async () => { await new Promise((r) => setTimeout(r, 20)) })
    expect(screen.queryByRole('dialog', { name: /open this file\?/i })).not.toBeInTheDocument()
  })

  it('asks "Open this file?" naming the sender, the file and its size, with Open focused', async () => {
    asHandoffTab()
    offer('house.skp', 2048)
    await renderAndLoad()
    const d = await dialog()
    expect(within(d).getByText('site.example:8443 wants to open house.skp (2.0 KB) in Hew.')).toBeInTheDocument()
    const open = within(d).getByRole('button', { name: 'Open' })
    expect(open).toHaveFocus()
    expect(within(d).getByRole('button', { name: /^cancel$/i })).toBeInTheDocument()
  })

  it('shows at most 120 characters of the name, as text', async () => {
    asHandoffTab()
    const long = `<b>${'a'.repeat(200)}</b>.skp`
    offer(long)
    await renderAndLoad()
    const d = await dialog()
    expect(d.querySelector('b')).toBeNull()
    expect(d.textContent).toContain(`${long.slice(0, 120)}…`)
    expect(d.textContent).not.toContain(long.slice(0, 121))
  })

  it('Cancel replies declined and closes the dialog; nothing opens', async () => {
    asHandoffTab()
    const reply = offer('house.skp')
    await renderAndLoad()
    const d = await dialog()
    fireEvent.click(within(d).getByRole('button', { name: /^cancel$/i }))
    await waitFor(() => expect(screen.queryByRole('dialog', { name: /open this file\?/i })).not.toBeInTheDocument())
    expect(reply).toHaveBeenCalledTimes(1)
    expect(reply).toHaveBeenCalledWith('declined')
    expect(scene.open_skp_begin).not.toHaveBeenCalled()
  })

  it('Escape replies declined', async () => {
    asHandoffTab()
    const reply = offer('house.skp')
    await renderAndLoad()
    await dialog()
    fireEvent.keyDown(document, { key: 'Escape', code: 'Escape' })
    await waitFor(() => expect(reply).toHaveBeenCalledWith('declined'))
    expect(screen.queryByRole('dialog', { name: /open this file\?/i })).not.toBeInTheDocument()
  })

  it('a kind a drop would import (.stl) toasts the existing refusal, replies unsupported, shows no dialog', async () => {
    asHandoffTab()
    const reply = offer('part.stl')
    await renderAndLoad()
    expect(await screen.findByText('Hew cannot open this kind of file.')).toBeInTheDocument()
    expect(reply).toHaveBeenCalledWith('unsupported')
    expect(screen.queryByRole('dialog', { name: /open this file\?/i })).not.toBeInTheDocument()
  })

  // Diagnosis DG1 (playtest line 22): the welcome/recovery effect reads
  // siteHandoffBootingRef AFTER awaiting recoveryStore.list(); a handoff that
  // ends before that await resolves has already cleared the ref.
  describe('a handoff that ends before the slow recovery lookup resolves', () => {
    let release: () => void
    beforeEach(() => {
      recoveryState.listGate = new Promise<void>((r) => { release = r })
    })
    afterEach(() => {
      release()
      recoveryState.listGate = null
    })

    it('an unsupported kind (.stl) never opens the welcome screen', async () => {
      asHandoffTab()
      setShowWelcome(true)
      const reply = offer('model.stl')
      await renderAndLoad()
      await waitFor(() => expect(reply).toHaveBeenCalledWith('unsupported'))
      release()
      await act(async () => { await new Promise((r) => setTimeout(r, 50)) })
      expect(screen.queryByRole('dialog', { name: /welcome to hew/i })).not.toBeInTheDocument()
    })

    it('an unsupported kind never opens the recovery offer', async () => {
      asHandoffTab()
      recoveryState.listings = [{ slot: 'web', meta: { version: 1, savedAt: Date.now(), name: 'Crashed Doc', path: null } }]
      const reply = offer('model.stl')
      await renderAndLoad()
      await waitFor(() => expect(reply).toHaveBeenCalledWith('unsupported'))
      release()
      await act(async () => { await new Promise((r) => setTimeout(r, 50)) })
      expect(screen.queryByRole('dialog', { name: /recover unsaved document/i })).not.toBeInTheDocument()
    })

    it('a declined handoff (Cancel) never opens the welcome screen', async () => {
      asHandoffTab()
      setShowWelcome(true)
      const reply = offer('house.skp')
      await renderAndLoad()
      const d = await dialog()
      fireEvent.click(within(d).getByRole('button', { name: /^cancel$/i }))
      await waitFor(() => expect(reply).toHaveBeenCalledWith('declined'))
      release()
      await act(async () => { await new Promise((r) => setTimeout(r, 50)) })
      expect(screen.queryByRole('dialog', { name: /welcome to hew/i })).not.toBeInTheDocument()
    })
  })

  it('Open on a .skp opens it as the document and replies opened', async () => {
    asHandoffTab()
    const reply = offer('house.skp')
    await renderAndLoad()
    const d = await dialog()
    fireEvent.click(within(d).getByRole('button', { name: 'Open' }))
    await waitFor(() => expect(reply).toHaveBeenCalledWith('opened'))
    expect(scene.open_skp_begin).toHaveBeenCalledTimes(1)
    expect(reply).toHaveBeenCalledTimes(1)
    expect(screen.queryByRole('dialog', { name: /open this file\?/i })).not.toBeInTheDocument()
    expect(await screen.findByText('house.skp')).toBeInTheDocument()
  })

  it('Open on a .hew loads it and replies opened', async () => {
    asHandoffTab()
    const reply = offer('plan.hew')
    await renderAndLoad()
    const d = await dialog()
    fireEvent.click(within(d).getByRole('button', { name: 'Open' }))
    await waitFor(() => expect(reply).toHaveBeenCalledWith('opened'))
    expect(mockScene.load).toHaveBeenCalledTimes(1)
    expect(await screen.findByText('plan.hew')).toBeInTheDocument()
  })

  it('an open that fails shows "Open failed" (not "Drop open failed") and replies failed', async () => {
    asHandoffTab()
    scene.open_skp_begin = vi.fn(() => {
      throw new Error('damaged file')
    })
    const reply = offer('house.skp')
    await renderAndLoad()
    const d = await dialog()
    fireEvent.click(within(d).getByRole('button', { name: 'Open' }))
    await waitFor(() => expect(reply).toHaveBeenCalledWith('failed'))
    expect(await screen.findByText(/Open failed: /)).toBeInTheDocument()
    expect(screen.queryByText(/Drop open failed/)).not.toBeInTheDocument()
    expect(reply).toHaveBeenCalledTimes(1)
  })

  it('a .hew the kernel will not load shows the kernel\'s reason, as a drop does, and replies failed', async () => {
    asHandoffTab()
    mockScene.load = vi.fn(() => {
      throw new Error('bad hew')
    })
    const reply = offer('plan.hew')
    await renderAndLoad()
    const d = await dialog()
    fireEvent.click(within(d).getByRole('button', { name: 'Open' }))
    await waitFor(() => expect(reply).toHaveBeenCalledWith('failed'))
    expect(await screen.findByText(/bad hew/)).toBeInTheDocument()
  })

  it('over unsaved work, Open asks first; Cancel there replies declined and opens nothing', async () => {
    asHandoffTab()
    const reply = offer('house.skp')
    await renderAndLoad()
    const d = await dialog()
    const harness = (window as unknown as { __hew_test: { addNodeTag: (k: string, i: string, p: string[]) => void } }).__hew_test
    act(() => harness.addNodeTag('object', '1', ['tag']))
    fireEvent.click(within(d).getByRole('button', { name: 'Open' }))
    const unsaved = await screen.findByRole('dialog', { name: /unsaved changes/i })
    fireEvent.click(within(unsaved).getByRole('button', { name: /^cancel$/i }))
    await waitFor(() => expect(reply).toHaveBeenCalledWith('declined'))
    expect(scene.open_skp_begin).not.toHaveBeenCalled()
  })
})

describe('App — welcome screen', () => {
  it('opens on a bare launch and closes into the blank document', async () => {
    setShowWelcome(true)
    await renderAndLoad()
    const dialog = await screen.findByRole('dialog', { name: /welcome to hew/i })
    expect(dialog).toBeInTheDocument()
    fireEvent.click(screen.getByRole('button', { name: /start modeling/i }))
    expect(screen.queryByRole('dialog', { name: /welcome to hew/i })).not.toBeInTheDocument()
  })

  it('yields to the crash-recovery prompt (recovery wins the startup handoff)', async () => {
    setShowWelcome(true)
    recoveryState.listings = [
      { slot: 'web', meta: { version: 1, savedAt: Date.now(), name: 'Crashed Doc', path: null } },
    ]
    await renderAndLoad()
    await screen.findByRole('dialog', { name: /recover unsaved document/i })
    expect(screen.queryByRole('dialog', { name: /welcome to hew/i })).not.toBeInTheDocument()
  })

  it.each([
    [true, 1],
    [false, 0],
  ])('says why Save will ask for a location (path withheld: %s)', async (pathWithheld, notes) => {
    const meta = { version: 1 as const, savedAt: Date.now(), name: 'Crashed Doc', path: null }
    recoveryState.listings = [{ slot: 'web', meta }]
    recoveryState.claim.mockResolvedValue({
      bytes: new Uint8Array([1]),
      meta: { ...meta, format: 'hew' },
      source: null,
      pathWithheld,
    })
    await renderAndLoad()
    const dialog = await screen.findByRole('dialog', { name: /recover unsaved document/i })
    await act(async () => {
      fireEvent.click(within(dialog).getByRole('button', { name: /^recover/i }))
    })
    await waitFor(() => expect(recoveryState.claim).toHaveBeenCalled())
    await waitFor(() => expect(document.title).toContain('Crashed Doc'))
    expect(screen.queryAllByText(/can’t save over the original file/)).toHaveLength(notes)
  })

  describe('a recovered snapshot is re-homed only once it has loaded', () => {
    const meta = { version: 1 as const, savedAt: Date.now(), name: 'Crashed Doc', path: null }
    const claimed = (byte: number) => ({ bytes: new Uint8Array([byte]), meta: { ...meta, format: 'hew' }, source: null })
    const defaultLoad = mockScene.load
    afterEach(() => { mockScene.load = defaultLoad })

    async function recover(): Promise<void> {
      await renderAndLoad()
      const dialog = await screen.findByRole('dialog', { name: /recover unsaved document/i })
      await act(async () => {
        fireEvent.click(within(dialog).getByRole('button', { name: /^recover/i }))
      })
    }

    it('adopts a snapshot that loaded', async () => {
      recoveryState.listings = [{ slot: 'gone', meta }]
      recoveryState.claim.mockResolvedValue(claimed(1))
      await recover()
      await waitFor(() => expect(recoveryState.adopt).toHaveBeenCalledWith('gone'))
    })

    it('leaves a snapshot that will not load, and says it is kept', async () => {
      recoveryState.listings = [{ slot: 'gone', meta }]
      recoveryState.claim.mockResolvedValue(claimed(1))
      mockScene.load = vi.fn(() => { throw new Error('damaged') })
      await recover()
      expect(await screen.findByText(/Hew kept the autosaved copy/)).toBeInTheDocument()
      expect(recoveryState.adopt).not.toHaveBeenCalled()
      expect(recoveryState.clear).not.toHaveBeenCalled()
    })

    it('tries the next copy when the newest will not load (web)', async () => {
      recoveryState.listings = [{ slot: 'bad', meta }, { slot: 'good', meta }]
      recoveryState.claim.mockImplementation(async (slot: string) => claimed(slot === 'bad' ? 0 : 1))
      mockScene.load = vi.fn((bytes: Uint8Array) => { if (bytes[0] === 0) throw new Error('damaged') })
      await recover()
      await waitFor(() => expect(recoveryState.adopt).toHaveBeenCalledWith('good'))
      expect(recoveryState.adopt).toHaveBeenCalledTimes(1)
    })
  })

  it('opens after the recovery prompt is discarded (KB-39: declining is a fresh launch)', async () => {
    setShowWelcome(true)
    recoveryState.listings = [
      { slot: 'web', meta: { version: 1, savedAt: Date.now(), name: 'Crashed Doc', path: null } },
    ]
    await renderAndLoad()
    await screen.findByRole('dialog', { name: /recover unsaved document/i })
    fireEvent.click(screen.getByRole('button', { name: /^discard$/i }))
    await screen.findByRole('dialog', { name: /welcome to hew/i })
  })

  it('opens after the recovery prompt is dismissed with Escape (KB-39)', async () => {
    setShowWelcome(true)
    recoveryState.listings = [
      { slot: 'web', meta: { version: 1, savedAt: Date.now(), name: 'Crashed Doc', path: null } },
    ]
    await renderAndLoad()
    await screen.findByRole('dialog', { name: /recover unsaved document/i })
    fireEvent.keyDown(document, { key: 'Escape' })
    await screen.findByRole('dialog', { name: /welcome to hew/i })
  })

  it('answers Escape from the moment it appears', async () => {
    setShowWelcome(true)
    // Observe the DOM so the key arrives as soon as the dialog does, before
    // anything a later task would install.
    const pressed = new Promise<void>((resolve) => {
      const observer = new MutationObserver(() => {
        if (document.querySelector('.hw-welcome') === null) return
        observer.disconnect()
        fireEvent.keyDown(document, { key: 'Escape' })
        resolve()
      })
      observer.observe(document.body, { childList: true, subtree: true })
    })
    await renderAndLoad()
    await pressed
    await waitFor(() =>
      expect(screen.queryByRole('dialog', { name: /welcome to hew/i })).not.toBeInTheDocument(),
    )
  })

  it('swallows app shortcuts while open — no tool switch, no palette stacked underneath', async () => {
    setShowWelcome(true)
    await renderAndLoad()
    await screen.findByRole('dialog', { name: /welcome to hew/i })

    // Bare-letter tool shortcut and the Ctrl+K palette must both be inert
    // behind the modal (its overlay blocks the pointer but not the keyboard).
    fireEvent.keyDown(document, { key: 'r' })
    fireEvent.keyDown(document, { key: 'k', ctrlKey: true })
    expect(screen.queryByRole('dialog', { name: /command palette/i })).not.toBeInTheDocument()

    // Escape still dismisses the welcome screen itself…
    fireEvent.keyDown(document, { key: 'Escape' })
    expect(screen.queryByRole('dialog', { name: /welcome to hew/i })).not.toBeInTheDocument()

    // …and the earlier 'r' never reached the tool registry.
    fireEvent.click(screen.getByRole('button', { name: /^draw$/i }))
    const rectangleItem = menubar().getByText('Rectangle').closest('div')
    expect(rectangleItem?.textContent).not.toContain('✓')
  })

  it('Select All does nothing while open (the native key equivalent runs before the page)', async () => {
    setShowWelcome(true)
    await renderAndLoad()
    await screen.findByRole('dialog', { name: /welcome to hew/i })
    const selectAll = vi.fn()
    const calls = vi.mocked(Viewport).mock.calls
    const { apiRef } = calls[calls.length - 1][0] as { apiRef?: { current: { selectAll: () => void } | null } }
    act(() => {
      if (apiRef !== undefined) apiRef.current = { selectAll }
    })
    fireEvent.click(menubar().getByRole('button', { name: /^edit$/i }))
    fireEvent.mouseDown(menubar().getByText('Select All'))
    expect(selectAll).not.toHaveBeenCalled()

    // Once the welcome screen is gone the same command selects.
    fireEvent.click(screen.getByRole('button', { name: /start modeling/i }))
    fireEvent.click(menubar().getByRole('button', { name: /^edit$/i }))
    fireEvent.mouseDown(menubar().getByText('Select All'))
    expect(selectAll).toHaveBeenCalledOnce()
  })
})

describe('App — web settings modal', () => {
  it('is a labelled modal dialog, so the keymap\'s open-dialog guard covers it', async () => {
    await renderAndLoad()
    fireEvent.keyDown(document, { key: ',', code: 'Comma', ctrlKey: true })
    const dialog = await screen.findByRole('dialog', { name: 'Settings' })
    expect(dialog).toHaveAttribute('aria-modal', 'true')
    // A bare key (Space = Select tool) stays out of the commands behind it:
    // the dispatcher would have claimed (preventDefault-ed) it otherwise.
    const notClaimed = fireEvent.keyDown(within(dialog).getByRole('tab', { name: 'Controls' }), { key: ' ', code: 'Space' })
    expect(notClaimed).toBe(true)
  })
})

describe('App — web settings modal Escape (KB-16)', () => {
  it('closes with Escape', async () => {
    await renderAndLoad()
    fireEvent.keyDown(document, { key: ',', code: 'Comma', ctrlKey: true })
    await screen.findByRole('dialog', { name: 'Settings' })
    fireEvent.keyDown(document.body, { key: 'Escape' })
    expect(screen.queryByRole('dialog', { name: 'Settings' })).not.toBeInTheDocument()
  })
})

describe('App — web settings modal Escape with an open child (KB-16)', () => {
  it('leaves Settings open while a child popup is open, then closes it', async () => {
    await renderAndLoad()
    fireEvent.keyDown(document, { key: ',', code: 'Comma', ctrlKey: true })
    await screen.findByRole('dialog', { name: 'Settings' })
    const child = document.createElement('div')
    child.setAttribute('role', 'menu')
    document.body.appendChild(child)
    fireEvent.keyDown(child, { key: 'Escape' })
    expect(screen.getByRole('dialog', { name: 'Settings' })).toBeInTheDocument()
    child.remove()
    fireEvent.keyDown(document.body, { key: 'Escape' })
    expect(screen.queryByRole('dialog', { name: 'Settings' })).not.toBeInTheDocument()
  })
})

describe('App — document changes prune dead handles from the selection', () => {
  // The maintainer's repro: copy a cube, 3x the copy into an array, Undo —
  // Object Info still said "3 selected" and the dock stayed in Multi mode
  // (both read the app selection) while the Outliner (which re-reads the
  // document) correctly showed one object. handleDocumentChanged is the
  // choke point every mutation funnels through (undo/redo included), so the
  // prune lives there and covers every path that can kill selected nodes.
  const originalObjectIds = mockScene.object_ids

  afterEach(() => {
    mockScene.object_ids = originalObjectIds
    delete (mockScene as Record<string, unknown>).scene_undo
  })

  it('a selection over removed objects shrinks to the survivors after undo', async () => {
    await renderAndLoad()
    const harness = (window as unknown as {
      __hew_test: {
        selectObjects(ids: string[]): void
        getSelection(): { kind: string; id: string }[]
        undo(): void
      }
    }).__hew_test
    expect(harness).toBeDefined()

    // Three live objects, all selected (the post-array state).
    mockScene.object_ids = () => BigUint64Array.from([1n, 2n, 3n])
    act(() => harness.selectObjects(['1', '2', '3']))
    expect(harness.getSelection()).toHaveLength(3)

    // Undo removes two of them (the harness's headless arm reconciles via
    // handleDocumentChanged, the same choke point every entry drives).
    ;(mockScene as Record<string, unknown>).scene_undo = () => ({ free: () => { /* no-op */ } })
    mockScene.object_ids = () => BigUint64Array.from([1n])
    act(() => harness.undo())

    expect(harness.getSelection()).toEqual([{ kind: 'object', id: '1' }])
  })
})

describe('App — autosave arm/disarm (recovery-snapshot timer, Lane F adversarial-review finding)', () => {
  /**
   * `armAutosaveTick`/`runAutosaveTick`/`clearRecoverySnapshot` (App.tsx
   * ~540-720, ~1862-1869) are component-internal closures — nothing to
   * import and unit-test directly. Their only externally-observable effect
   * is exactly two calls: `recoveryState.write` (the mocked
   * `io/recoveryStore`'s write, above) and `recoveryState.clear`. Driving a
   * REAL document mutation through the harness and asserting on those call
   * counts under fake timers tests the real arm/disarm state machine (a
   * used-to-be-unconditional `setInterval` replaced with an armed-on-dirty/
   * disarmed-on-clean `setTimeout`) end to end, rather than reimplementing
   * its internals in the test.
   *
   * `mutateDocument()` uses `undo()` purely as a MUTATION TRIGGER, not
   * because undo itself matters: in this headless (viewport-less) test
   * environment the harness's `undo()` falls back to `act((s) =>
   * s.scene_undo().free())` (harness.ts), which calls `deps.reconcile()` —
   * the SAME `handleDocumentChanged` choke point every real edit (draw,
   * push/pull, paint, …) funnels through, including the `armAutosaveTick()`
   * call at its end (mirrors the "document changes prune dead handles"
   * describe block above, which established this exact pattern).
   * `can_scene_undo()` is never consulted on this headless path, so the
   * stub scene needs nothing beyond a `scene_undo` stub.
   */
  function mutateDocument(): void {
    ;(mockScene as Record<string, unknown>).scene_undo = () => ({ free: () => { /* no-op */ } })
    const harness = (window as unknown as { __hew_test: { undo(): void } }).__hew_test
    act(() => harness.undo())
  }

  beforeEach(() => {
    vi.clearAllMocks()
  })

  afterEach(() => {
    // Belt-and-suspenders: a test that throws mid-body before reaching its
    // own `finally` must not leave fake timers installed for the NEXT
    // test/describe block in this file.
    vi.useRealTimers()
  })

  it('a document mutation arms exactly one autosave timer (repeated mutations coalesce)', async () => {
    await renderAndLoad()
    vi.useFakeTimers()

    mutateDocument()
    await act(async () => {
      await vi.advanceTimersByTimeAsync(AUTOSAVE_INTERVAL_MS / 2)
    })
    // A second mutation while the first timer is still pending must NOT
    // arm an independent second timer (armAutosaveTick's `if
    // (autosaveTimerRef.current === null)` guard).
    mutateDocument()
    await act(async () => {
      await vi.advanceTimersByTimeAsync(AUTOSAVE_INTERVAL_MS / 2)
    })
    // The one (coalesced) timer fires here, 12s after the FIRST mutation.
    expect(recoveryState.write).toHaveBeenCalledTimes(1)
    // If the second mutation HAD armed its own independent timer (due 12s
    // after ITS OWN arm time, i.e. 6s from here), it would fire during this
    // advance — it must not.
    await act(async () => {
      await vi.advanceTimersByTimeAsync(AUTOSAVE_INTERVAL_MS / 2)
    })
    expect(recoveryState.write).toHaveBeenCalledTimes(1)
  })

  it('a successful recovery write disarms the tick until the next mutation', async () => {
    await renderAndLoad()
    vi.useFakeTimers()

    mutateDocument()
    await act(async () => {
      await vi.advanceTimersByTimeAsync(AUTOSAVE_INTERVAL_MS)
    })
    expect(recoveryState.write).toHaveBeenCalledTimes(1)

    // No new mutation — advancing further must not fire another write: the
    // successful write's `.then()` left the tick disarmed.
    await act(async () => {
      await vi.advanceTimersByTimeAsync(AUTOSAVE_INTERVAL_MS * 2)
    })
    expect(recoveryState.write).toHaveBeenCalledTimes(1)

    // A fresh mutation re-arms it.
    mutateDocument()
    await act(async () => {
      await vi.advanceTimersByTimeAsync(AUTOSAVE_INTERVAL_MS)
    })
    expect(recoveryState.write).toHaveBeenCalledTimes(2)
  })

  it('a write failure re-arms the tick (retries on the next interval, not silently)', async () => {
    await renderAndLoad()
    recoveryState.write.mockRejectedValueOnce(new Error('write failed'))
    vi.useFakeTimers()

    mutateDocument()
    await act(async () => {
      await vi.advanceTimersByTimeAsync(AUTOSAVE_INTERVAL_MS)
    })
    expect(recoveryState.write).toHaveBeenCalledTimes(1)

    // No new mutation this time — the FAILED write's `.catch()` must have
    // re-armed the tick on its own (unlike the successful-write case
    // above, where nothing re-arms without a fresh edit).
    await act(async () => {
      await vi.advanceTimersByTimeAsync(AUTOSAVE_INTERVAL_MS)
    })
    expect(recoveryState.write).toHaveBeenCalledTimes(2)
  })

  it('a failed recovery write warns until a later one succeeds', async () => {
    await renderAndLoad()
    recoveryState.write.mockRejectedValueOnce(new Error('quota')).mockRejectedValueOnce(new Error('quota'))
    vi.useFakeTimers()
    const tick = () => act(async () => { await vi.advanceTimersByTimeAsync(AUTOSAVE_INTERVAL_MS) })
    const warning = () => screen.queryAllByText(/couldn’t save a complete recovery copy/)

    mutateDocument()
    await tick()
    expect(warning()).toHaveLength(1)
    // Still failing: still there, and not stacked.
    await tick()
    expect(warning()).toHaveLength(1)
    await tick()
    expect(recoveryState.write).toHaveBeenCalledTimes(3)
    expect(warning()).toHaveLength(0)
  })

  it('a dismissed warning is not repeated by the retries', async () => {
    await renderAndLoad()
    recoveryState.write.mockRejectedValue(new Error('quota'))
    vi.useFakeTimers()
    const tick = () => act(async () => { await vi.advanceTimersByTimeAsync(AUTOSAVE_INTERVAL_MS) })

    mutateDocument()
    await tick()
    fireEvent.click(screen.getByText(/couldn’t save a complete recovery copy/))
    expect(screen.queryByText(/couldn’t save a complete recovery copy/)).not.toBeInTheDocument()
    await tick()
    expect(recoveryState.write).toHaveBeenCalledTimes(2)
    expect(screen.queryByText(/couldn’t save a complete recovery copy/)).not.toBeInTheDocument()
  })

  it('still stores an unbound snapshot when its .skp source cannot be written', async () => {
    await renderAndLoad()
    ;(mockScene as Record<string, unknown>).skp_source = () => new Uint8Array([9])
    recoveryState.writeSource.mockImplementation(async (source) => { if (source !== null) throw new Error('quota') })
    vi.useFakeTimers()
    try {
      mutateDocument()
      await act(async () => { await vi.advanceTimersByTimeAsync(AUTOSAVE_INTERVAL_MS) })
      expect(recoveryState.write).toHaveBeenCalledTimes(1)
      expect(recoveryState.write.mock.calls[0][2]).toEqual({ dropSource: true })
      expect(screen.getByText(/couldn’t save a complete recovery copy/)).toBeInTheDocument()
    } finally {
      ;(mockScene as Record<string, unknown>).skp_source = () => undefined
      recoveryState.writeSource.mockImplementation(async () => {})
    }
  })

  it('keeps the .skp source it has just stored when it writes the snapshot', async () => {
    await renderAndLoad()
    ;(mockScene as Record<string, unknown>).skp_source = () => new Uint8Array([9])
    recoveryState.writeSource.mockClear()
    vi.useFakeTimers()
    try {
      mutateDocument()
      await act(async () => { await vi.advanceTimersByTimeAsync(AUTOSAVE_INTERVAL_MS) })
      expect(recoveryState.writeSource.mock.calls).toEqual([[new Uint8Array([9])]])
      expect(recoveryState.write).toHaveBeenCalledTimes(1)
      expect((recoveryState.write.mock.calls[0][2] as { dropSource?: boolean } | undefined)?.dropSource).not.toBe(true)
    } finally {
      ;(mockScene as Record<string, unknown>).skp_source = () => undefined
    }
  })

  it('leaves the stored .skp source alone when the snapshot will not store either', async () => {
    await renderAndLoad()
    ;(mockScene as Record<string, unknown>).skp_source = () => new Uint8Array([9])
    recoveryState.writeSource.mockImplementation(async () => { throw new Error('quota') })
    recoveryState.write.mockRejectedValue(new Error('quota'))
    vi.useFakeTimers()
    try {
      mutateDocument()
      await act(async () => { await vi.advanceTimersByTimeAsync(AUTOSAVE_INTERVAL_MS) })
      expect(recoveryState.writeSource).not.toHaveBeenCalledWith(null)
    } finally {
      ;(mockScene as Record<string, unknown>).skp_source = () => undefined
      recoveryState.writeSource.mockImplementation(async () => {})
    }
  })

  it('an earlier write finishing late does not withdraw the warning of a newer one', async () => {
    await renderAndLoad()
    let finishFirst!: () => void
    recoveryState.write
      .mockImplementationOnce(() => new Promise<void>((resolve) => { finishFirst = resolve }))
      .mockRejectedValue(new Error('quota'))
    vi.useFakeTimers()
    const tick = () => act(async () => { await vi.advanceTimersByTimeAsync(AUTOSAVE_INTERVAL_MS) })

    mutateDocument()
    await tick()
    mutateDocument()
    await tick()
    expect(screen.getByText(/couldn’t save a complete recovery copy/)).toBeInTheDocument()
    await act(async () => { finishFirst() })
    expect(screen.getByText(/couldn’t save a complete recovery copy/)).toBeInTheDocument()
  })

  it('makes one recovery store, not one per render', async () => {
    recoveryState.made = 0
    await renderAndLoad()
    mutateDocument()
    // A second web store would answer the first one's presence ping with
    // this tab's own id and hide the snapshot a reload should be offered.
    expect(recoveryState.made).toBe(1)
  })

  it('no autosave write ever fires on a clean, never-edited document', async () => {
    await renderAndLoad()
    vi.useFakeTimers()

    await act(async () => {
      await vi.advanceTimersByTimeAsync(AUTOSAVE_INTERVAL_MS * 3)
    })
    expect(recoveryState.write).not.toHaveBeenCalled()
  })

  it('File ▸ New (discarding a dirty document) cancels the pending autosave timer outright', async () => {
    await renderAndLoad()
    vi.useFakeTimers()

    // Dirty the document — armAutosaveTick fires, a timer is pending.
    mutateDocument()

    // File ▸ New on a dirty (non-pristine) document: `isPristineDocument`
    // is false, so `newDocument()` awaits `confirmDiscard()` — the in-app
    // Unsaved Changes dialog (Lane C) — and Don't Save resets in place and
    // calls `clearRecoverySnapshot()`.
    fireEvent.click(screen.getByRole('button', { name: /^file$/i }))
    fireEvent.mouseDown(menubar().getByText('New'))
    // Flush to the dialog, answer it, then flush the applyLoadedBytes/
    // clearRecoverySnapshot chain — small fake-time advances (rather than
    // `waitFor`, which polls on REAL timers and would hang here) cover both
    // pending microtasks and any short setTimeout/rAF step along the way.
    await act(async () => {
      await vi.advanceTimersByTimeAsync(50)
    })
    const dialog = screen.getByRole('dialog', { name: /unsaved changes/i })
    fireEvent.click(within(dialog).getByRole('button', { name: /don.t save/i }))
    await act(async () => {
      await vi.advanceTimersByTimeAsync(50)
    })
    expect(recoveryState.clear).toHaveBeenCalled()

    // The ORIGINAL pending timer (armed by the pre-New mutation, still
    // ~11.95s from firing) must not go on to fire a write —
    // `clearRecoverySnapshot` cancels it outright (`clearTimeout`), rather
    // than merely relying on the next tick finding a clean document (which
    // would look identical from `write`'s call count alone at the FIRST
    // interval, but is a materially different — weaker — guarantee than
    // "cancelled").
    await act(async () => {
      await vi.advanceTimersByTimeAsync(AUTOSAVE_INTERVAL_MS * 2)
    })
    expect(recoveryState.write).not.toHaveBeenCalled()
  })
})

describe('App — Lane C: dirty is derived from the kernel saved mark', () => {
  // mockScene.at_saved_mark defaults to a static `false` (see its own doc
  // comment above) — mirroring the OLD unconditional "any mutation dirties"
  // behavior for every test that doesn't care about this. This suite
  // overrides it per test to exercise the actual undo-to-clean derivation
  // (`afterMutation`'s `atSavedMark` parameter, documentSession.ts).
  const originalAtSavedMark = mockScene.at_saved_mark

  afterEach(() => {
    mockScene.at_saved_mark = originalAtSavedMark
    delete (mockScene as Record<string, unknown>).scene_undo
  })

  it('undoing back to the saved mark clears the dirty title dot — no re-save needed', async () => {
    await renderAndLoad()
    const harness = (window as unknown as {
      __hew_test: { addNodeTag: (kind: string, id: string, path: string[]) => void; undo: () => void }
    }).__hew_test

    // A real mutation dirties the document (at_saved_mark's default false).
    act(() => harness.addNodeTag('object', '1', ['tag']))
    expect(document.title.startsWith('•')).toBe(true)

    // Undo lands exactly back at the saved mark: at_saved_mark now reports
    // true, and handleDocumentChanged (the choke point every undo/redo
    // reconciles through) recomputes dirty from it — no explicit "clean"
    // action, no re-save, matching every other undo-aware editor.
    mockScene.at_saved_mark = () => true
    ;(mockScene as Record<string, unknown>).scene_undo = () => ({ free: () => { /* no-op */ } })
    act(() => harness.undo())

    expect(document.title.startsWith('•')).toBe(false)
  })

  it('undoing while NOT at the saved mark leaves the title dirty', async () => {
    await renderAndLoad()
    const harness = (window as unknown as {
      __hew_test: { addNodeTag: (kind: string, id: string, path: string[]) => void; undo: () => void }
    }).__hew_test

    act(() => harness.addNodeTag('object', '1', ['tag']))
    expect(document.title.startsWith('•')).toBe(true)

    // Undo one step, but the saved mark sits somewhere else entirely
    // (at_saved_mark stays false) — still dirty.
    ;(mockScene as Record<string, unknown>).scene_undo = () => ({ free: () => { /* no-op */ } })
    act(() => harness.undo())

    expect(document.title.startsWith('•')).toBe(true)
  })

  // Session bookkeeping (Lane C follow-up, maintainer playtest): entering
  // or leaving a group/component edit session pushes a real, undoable
  // kernel action, but the kernel's `content_depth` ignores it — the
  // saved mark (and therefore `at_saved_mark()`) doesn't move. This test
  // stands in for that at the App/documentSession seam: whatever mutation
  // fires, if the kernel reports `at_saved_mark(): true` right through it
  // (exactly what a pure-bookkeeping action does), the derived `dirty`
  // must stay false — no separate bookkeeping-awareness needed above the
  // kernel's own `at_saved_mark` boundary.
  it('a mutation the kernel reports as still-at-the-saved-mark (a bookkeeping action) never dirties the title', async () => {
    await renderAndLoad()
    const harness = (window as unknown as {
      __hew_test: { addNodeTag: (kind: string, id: string, path: string[]) => void }
    }).__hew_test

    mockScene.at_saved_mark = () => true
    act(() => harness.addNodeTag('object', '1', ['tag']))

    expect(document.title.startsWith('•')).toBe(false)
  })
})

describe('App — Lock and Unlock dirty the document', () => {
  // A lock is a real, undoable kernel change that draws nothing new, so no
  // viewport refresh reports it: the App has to mark the document itself.
  const m = mockScene as Record<string, unknown>
  const KEYS = ['object_ids', 'group_ids', 'instance_ids', 'node_locked', 'set_nodes_locked']
  let prior: [string, unknown][] = []

  beforeEach(() => {
    prior = KEYS.map((k) => [k, m[k]])
    m.object_ids = () => new BigUint64Array([1n])
    m.group_ids = () => new BigUint64Array()
    m.instance_ids = () => new BigUint64Array()
    m.node_locked = () => true
    m.set_nodes_locked = vi.fn()
  })

  afterEach(() => {
    for (const [k, v] of prior) {
      if (v === undefined) delete m[k]
      else m[k] = v
    }
  })

  it('Edit ▸ Unlock ▸ All marks the document unsaved', async () => {
    await renderAndLoad()
    expect(document.title.startsWith('•')).toBe(false)

    fireEvent.click(screen.getByRole('button', { name: /^edit$/i }))
    fireEvent.mouseEnter(menubar().getByText('Unlock'))
    fireEvent.mouseDown(menubar().getByText('All'))

    expect(m.set_nodes_locked).toHaveBeenCalledOnce()
    expect(document.title.startsWith('•')).toBe(true)
  })
})

// ---------------------------------------------------------------------------
// App — confirmDiscard's Save-then-continue path (adversarial review
// finding): the in-app UnsavedChangesDialog's Save button runs the real
// save flow and only lets the original discard-triggering action (here,
// File ▸ New) proceed on an ACTUAL successful write — a cancelled/failed
// save must leave the dialog up, New un-run, and the document untouched.
// ---------------------------------------------------------------------------

describe('App — confirmDiscard: Save-then-continue (File ▸ New)', () => {
  const originalAtSavedMark = mockScene.at_saved_mark
  let fakeFileHost: FileHost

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
    mockScene.at_saved_mark = originalAtSavedMark
    delete (mockScene as Record<string, unknown>).scene_undo
    vi.mocked(makeFileHost).mockReset()
  })

  const dirtyTheDocument = async () => {
    await renderAndLoad()
    const harness = (window as unknown as {
      __hew_test: { addNodeTag: (kind: string, id: string, path: string[]) => void }
    }).__hew_test
    // mockScene.at_saved_mark defaults to a static `false` (see its own doc
    // comment), so any real mutation dirties the title.
    act(() => harness.addNodeTag('object', '1', ['tag']))
    expect(document.title.startsWith('•')).toBe(true)
  }

  const triggerNew = () => {
    fireEvent.click(screen.getByRole('button', { name: /^file$/i }))
    fireEvent.mouseDown(menubar().getByText('New'))
  }

  // The document has no file yet, so its Save is a Save As: the format is
  // chosen (the browser's in-app step here) along with the place.
  const continueSaveAs = async () => {
    const saveAs = await screen.findByRole('dialog', { name: /^save as$/i })
    fireEvent.click(within(saveAs).getByRole('button', { name: /^continue$/i }))
  }

  it('a successful Save in the dialog lets File ▸ New proceed', async () => {
    await dirtyTheDocument()
    mockScene.mark_saved.mockImplementationOnce(() => { mockScene.at_saved_mark = () => true })
    vi.mocked(fakeFileHost.saveAs).mockResolvedValue({ name: 'house.hew', format: 'hew', handle: '/tmp/house.hew' })

    triggerNew()
    const dialog = await screen.findByRole('dialog', { name: /unsaved changes/i })
    fireEvent.click(within(dialog).getByRole('button', { name: /^save$/i }))
    await continueSaveAs()

    await waitFor(() => expect(fakeFileHost.saveAs).toHaveBeenCalledOnce())
    expect(fakeFileHost.save).not.toHaveBeenCalled()
    // New proceeded: the blank-document load ran, and the dialog closed.
    await waitFor(() => expect(mockScene.load).toHaveBeenCalledOnce())
    expect(screen.queryByRole('dialog', { name: /unsaved changes/i })).not.toBeInTheDocument()
    // Written once: the dialog's Save, not again on the way to New.
    expect(fakeFileHost.saveAs).toHaveBeenCalledOnce()
    expect(fakeFileHost.save).not.toHaveBeenCalled()
  })

  it('a cancelled Save (host returns null — e.g. a dismissed Save As picker) blocks New and keeps the document', async () => {
    await dirtyTheDocument()
    vi.mocked(fakeFileHost.saveAs).mockResolvedValue(null)

    triggerNew()
    const dialog = await screen.findByRole('dialog', { name: /unsaved changes/i })
    fireEvent.click(within(dialog).getByRole('button', { name: /^save$/i }))
    await continueSaveAs()
    await waitFor(() => expect(fakeFileHost.saveAs).toHaveBeenCalledOnce())

    // The dialog stays up (Save didn't land) — New never ran, nothing was
    // discarded, and the document is exactly as dirty as before.
    expect(screen.getByRole('dialog', { name: /unsaved changes/i })).toBeInTheDocument()
    expect(mockScene.load).not.toHaveBeenCalled()
    expect(document.title.startsWith('•')).toBe(true)

    // The Save button is usable again (not stuck in "Saving…"), so the
    // user can retry or fall back to Don't Save/Cancel.
    expect(within(dialog).getByRole('button', { name: /^save$/i })).not.toBeDisabled()
  })
})

// ---------------------------------------------------------------------------
// App — Lane C: `undoRedoMenuLabels` (App.tsx) reaching the web MenuBar.
// ---------------------------------------------------------------------------

describe('App — Lane C: Edit menu shows the specific undo/redo entry label', () => {
  const originalHistoryEntriesJson = mockScene.history_entries_json
  const originalCanUndo = mockScene.can_scene_undo
  const originalCanRedo = mockScene.can_scene_redo

  beforeEach(() => {
    vi.clearAllMocks()
  })

  afterEach(() => {
    mockScene.history_entries_json = originalHistoryEntriesJson
    mockScene.can_scene_undo = originalCanUndo
    mockScene.can_scene_redo = originalCanRedo
  })

  it('shows "Undo <label>" / "Redo <label>" derived from the top undo/redo entry', async () => {
    mockScene.can_scene_undo = () => true
    mockScene.can_scene_redo = () => true
    mockScene.history_entries_json = () =>
      JSON.stringify({
        undo: [{ label: 'Push/Pull', origin: 'user' }],
        redo: [{ label: 'Move 1 object', origin: 'user' }],
        savedDepth: 1,
      })

    await renderAndLoad()
    fireEvent.click(screen.getByRole('button', { name: /^edit$/i }))
    expect(screen.getByText('Undo Push/Pull')).toBeInTheDocument()
    expect(screen.getByText('Redo Move 1 object')).toBeInTheDocument()
  })

  it('falls back to the bare verb when the history is empty, even with canUndo/canRedo true', async () => {
    mockScene.can_scene_undo = () => true
    mockScene.can_scene_redo = () => true
    mockScene.history_entries_json = () => JSON.stringify({ undo: [], redo: [], savedDepth: 0 })

    await renderAndLoad()
    fireEvent.click(screen.getByRole('button', { name: /^edit$/i }))
    expect(screen.getByText('Undo')).toBeInTheDocument()
    expect(screen.getByText('Redo')).toBeInTheDocument()
  })
})

// ---------------------------------------------------------------------------
// App — recovery snapshot clearing on a dirty→clean transition (Lane C
// follow-up, maintainer playtest repro): make changes (autosave writes a
// recovery snapshot while dirty), undo them all (the document reads clean),
// quit — no unsaved-changes prompt (correct), but the STALE snapshot must
// not survive to falsely offer recovery on the next launch. Covers the
// dirty→clean effect (`wasDirtyRef`) and the write/clear ordering
// `clearRecoverySnapshot` itself guarantees; the Tauri-close and
// beforeunload call sites are exercised directly in App.tsx and aren't
// reachable from jsdom (no real window close/Tauri shell here), so this
// suite covers the transition effect plus the beforeunload listener's own
// dirty gate (which IS reachable, via a dispatched event).
// ---------------------------------------------------------------------------

describe('App — recovery snapshot clearing on clean', () => {
  const originalAtSavedMark = mockScene.at_saved_mark

  beforeEach(() => {
    // `shouldAdvanceTime` keeps the fake clock ticking in step with real
    // time (dialogs.test.tsx's own pickup-polling precedent) so the kernel
    // load promise and RTL's `waitFor` polling still resolve normally,
    // while `vi.advanceTimersByTimeAsync` fast-forwards the 12s autosave
    // interval without the test actually waiting on it.
    vi.useFakeTimers({ shouldAdvanceTime: true })
  })

  afterEach(() => {
    vi.useRealTimers()
    mockScene.at_saved_mark = originalAtSavedMark
    delete (mockScene as Record<string, unknown>).scene_undo
  })

  it('clears the recovery snapshot when an undo lands back at the saved mark after an autosave write', async () => {
    await renderAndLoad()
    const harness = (window as unknown as {
      __hew_test: { addNodeTag: (kind: string, id: string, path: string[]) => void; undo: () => void }
    }).__hew_test

    act(() => harness.addNodeTag('object', '1', ['tag']))
    expect(document.title.startsWith('•')).toBe(true)

    // Let the 12s autosave tick fire and write a recovery snapshot while dirty.
    await act(async () => {
      await vi.advanceTimersByTimeAsync(12_000)
    })
    await waitFor(() => expect(recoveryState.write).toHaveBeenCalled())
    recoveryState.clear.mockClear()

    // Undo back to the saved mark — the document reads clean again, with
    // no explicit save/close/discard in between.
    mockScene.at_saved_mark = () => true
    ;(mockScene as Record<string, unknown>).scene_undo = () => ({ free: () => { /* no-op */ } })
    act(() => harness.undo())
    expect(document.title.startsWith('•')).toBe(false)

    await waitFor(() => expect(recoveryState.clear).toHaveBeenCalled())
  })

  it('keeps the snapshot while the document is still dirty (a close/unload check must not clear it)', async () => {
    await renderAndLoad()
    const harness = (window as unknown as {
      __hew_test: { addNodeTag: (kind: string, id: string, path: string[]) => void }
    }).__hew_test

    act(() => harness.addNodeTag('object', '1', ['tag']))
    expect(document.title.startsWith('•')).toBe(true)

    // The beforeunload listener only fires clearRecoverySnapshot when NOT
    // dirty (App.tsx) — a dirty document's snapshot is the whole point of
    // recovery, so it must survive an unload check.
    window.dispatchEvent(new Event('beforeunload', { cancelable: true }))
    await Promise.resolve()
    expect(recoveryState.clear).not.toHaveBeenCalled()
  })

  it('discards (clears) a write that resolves AFTER the document already went clean, instead of leaving the snapshot behind', async () => {
    let resolveWrite!: () => void
    recoveryState.write.mockImplementationOnce(
      () => new Promise<void>((resolve) => { resolveWrite = resolve }),
    )

    await renderAndLoad()
    const harness = (window as unknown as {
      __hew_test: { addNodeTag: (kind: string, id: string, path: string[]) => void; undo: () => void }
    }).__hew_test

    act(() => harness.addNodeTag('object', '1', ['tag']))
    expect(document.title.startsWith('•')).toBe(true)

    // The autosave tick fires; the write is deliberately left pending.
    await act(async () => {
      await vi.advanceTimersByTimeAsync(12_000)
    })
    expect(recoveryState.write).toHaveBeenCalled()

    // Undo back to the saved mark WHILE the write is still in flight.
    mockScene.at_saved_mark = () => true
    ;(mockScene as Record<string, unknown>).scene_undo = () => ({ free: () => { /* no-op */ } })
    act(() => harness.undo())
    expect(document.title.startsWith('•')).toBe(false)

    // clearRecoverySnapshot (fired by the dirty→clean transition) is
    // awaiting the still-in-flight write — clear() hasn't run yet.
    await Promise.resolve()
    await Promise.resolve()
    expect(recoveryState.clear).not.toHaveBeenCalled()

    // The write finally lands — clear() must run right after, so the
    // snapshot it just wrote never survives the clean transition.
    resolveWrite()
    await waitFor(() => expect(recoveryState.clear).toHaveBeenCalled())
  })

  it('does not clear recovery when a new edit lands while an older clear awaits a write', async () => {
    let resolveWrite!: () => void
    recoveryState.write.mockImplementationOnce(() => new Promise<void>((resolve) => { resolveWrite = resolve }))
    await renderAndLoad()
    const harness = (window as unknown as {
      __hew_test: { addNodeTag: (kind: string, id: string, path: string[]) => void; undo: () => void }
    }).__hew_test

    act(() => harness.addNodeTag('object', '1', ['before']))
    await act(async () => { await vi.advanceTimersByTimeAsync(12_000) })
    expect(recoveryState.write).toHaveBeenCalledOnce()

    mockScene.at_saved_mark = () => true
    ;(mockScene as Record<string, unknown>).scene_undo = () => ({ free: () => {} })
    act(() => harness.undo()) // starts clearRecoverySnapshot, awaiting the first write
    mockScene.at_saved_mark = () => false
    act(() => harness.addNodeTag('object', '1', ['after']))

    resolveWrite()
    await act(async () => { await Promise.resolve() })
    expect(recoveryState.clear).not.toHaveBeenCalled()
    await act(async () => { await vi.advanceTimersByTimeAsync(12_000) })
    expect(recoveryState.write).toHaveBeenCalledTimes(2)
  })
})

describe('App — v1.1 assets lane: viewport resync + current-material reset after delete/purge', () => {
  // Material/component delete and purge are panel-driven (MaterialPalette's
  // ×, ComponentsPanel's ×, the header's Purge Unused… button) — NOT tool
  // commits, so they don't automatically reach Viewport's internal
  // handleSceneRefresh the way a tool gesture does. doDeleteMaterial/
  // doDeleteComponent/confirmPurgeUnused must explicitly call
  // viewportApi.current?.refreshScene() (mirrors onAlphaCommitted's
  // syncMaterialOpacity precedent) or the deleted/purged geometry's
  // rendering never updates even though the kernel already changed.
  function latestViewportProps(): {
    apiRef?: { current: Record<string, unknown> | null }
  } {
    const calls = vi.mocked(Viewport).mock.calls
    return calls[calls.length - 1][0] as never
  }

  const priors: Partial<typeof mockScene> = {}
  function stub<K extends keyof typeof mockScene>(key: K, value: (typeof mockScene)[K]) {
    if (!(key in priors)) (priors as Record<string, unknown>)[key] = mockScene[key]
    ;(mockScene as Record<string, unknown>)[key] = value
  }
  afterEach(() => {
    for (const key of Object.keys(priors) as (keyof typeof mockScene)[]) {
      ;(mockScene as Record<string, unknown>)[key] = priors[key]
      delete priors[key]
    }
  })

  it('deleting an unused material calls refreshScene and, if it was the current material, resets currentMaterialId to the sentinel', async () => {
    const redInfo = { name: () => 'Red', r: () => 220, g: () => 30, b: () => 30, a: () => 255, has_texture: () => false, has_pbr: () => false, metallic: () => 0, roughness: () => 1 }
    stub('material_ids', () => BigUint64Array.from([7n]))
    stub('material_info', ((id: bigint) => (id === 7n ? redInfo : undefined)) as typeof mockScene.material_info)
    stub('material_usage', (() => 0) as typeof mockScene.material_usage)
    const deleteMaterial = vi.fn()
    stub('delete_material', deleteMaterial as typeof mockScene.delete_material)

    setTrayLayout({ ...DEFAULT_TRAY_LAYOUT, materials: true })
    await renderAndLoad()

    const { apiRef } = latestViewportProps()
    const refreshScene = vi.fn()
    act(() => { if (apiRef !== undefined) apiRef.current = { refreshScene } })

    // Select the swatch as current (Paint tool's active material) — the
    // thing that must be cleared once its material is gone.
    fireEvent.click(screen.getByTitle('Red'))
    expect(latestViewportProps().apiRef?.current).toBeTruthy()
    expect(vi.mocked(Viewport).mock.calls.at(-1)![0].currentMaterialId).toBe(7n)

    fireEvent.click(screen.getByRole('button', { name: 'Delete material Red' }))

    expect(deleteMaterial).toHaveBeenCalledWith(7n)
    expect(refreshScene, 'the viewport must re-tessellate after a material delete').toHaveBeenCalled()
    expect(
      vi.mocked(Viewport).mock.calls.at(-1)![0].currentMaterialId,
      'the deleted material must not stay "current"',
    ).toBe(MATERIAL_SENTINEL)
  })

  it('deleting a component definition with no instances calls refreshScene', async () => {
    stub('component_ids', () => BigUint64Array.from([9n]))
    stub('component_name', ((id: bigint) => (id === 9n ? 'Leg' : undefined)) as typeof mockScene.component_name)
    stub('definition_usage', (() => 0) as typeof mockScene.definition_usage)
    const deleteDefinition = vi.fn()
    stub('delete_definition', deleteDefinition as typeof mockScene.delete_definition)

    setTrayLayout({ ...DEFAULT_TRAY_LAYOUT, components: true })
    await renderAndLoad()

    const { apiRef } = latestViewportProps()
    const refreshScene = vi.fn()
    act(() => { if (apiRef !== undefined) apiRef.current = { refreshScene } })

    fireEvent.click(screen.getByRole('button', { name: /^delete component/i }))

    expect(deleteDefinition).toHaveBeenCalledWith(9n)
    expect(refreshScene, 'the viewport must re-tessellate after a definition delete').toHaveBeenCalled()
  })

  it('Purge Unused calls refreshScene and clears currentMaterialId when the current material was purged', async () => {
    const staleInfo = { name: () => 'Stray', r: () => 5, g: () => 5, b: () => 5, a: () => 255, has_texture: () => false, has_pbr: () => false, metallic: () => 0, roughness: () => 1 }
    let purged = false
    stub('material_ids', () => (purged ? new BigUint64Array() : BigUint64Array.from([11n])))
    stub('material_info', ((id: bigint) => (id === 11n && !purged ? staleInfo : undefined)) as typeof mockScene.material_info)
    stub('unused_materials', () => (purged ? new BigUint64Array() : BigUint64Array.from([11n])))
    stub('unused_definitions', () => new BigUint64Array())
    stub('purge_unused', (() => {
      purged = true
      return { materials: () => 1, definitions: () => 0 }
    }) as typeof mockScene.purge_unused)

    setTrayLayout({ ...DEFAULT_TRAY_LAYOUT, materials: true, components: true })
    await renderAndLoad()

    const { apiRef } = latestViewportProps()
    const refreshScene = vi.fn()
    act(() => { if (apiRef !== undefined) apiRef.current = { refreshScene } })

    fireEvent.click(screen.getByTitle('Stray'))
    expect(vi.mocked(Viewport).mock.calls.at(-1)![0].currentMaterialId).toBe(11n)

    fireEvent.click(screen.getByRole('button', { name: 'Purge Unused…' }))
    fireEvent.click(await screen.findByRole('button', { name: 'Purge' }))

    expect(refreshScene, 'the viewport must re-tessellate after a purge').toHaveBeenCalled()
    expect(
      vi.mocked(Viewport).mock.calls.at(-1)![0].currentMaterialId,
      'a purged material must not stay "current"',
    ).toBe(MATERIAL_SENTINEL)
  })
})

// ---------------------------------------------------------------------------
// App — the desktop's native save panel: Save As and Export choose the
// format in the platform's own panel (io/savePanel.ts) and write to the
// path it picked, never through the in-app format step or Export dialog.
// ---------------------------------------------------------------------------

describe('App — the native save panel chooses the format', () => {
  let fakeFileHost: FileHost
  const written = new Uint8Array([7, 7, 7])

  beforeEach(() => {
    vi.clearAllMocks()
    setTrayLayout(DEFAULT_TRAY_LAYOUT)
    vi.mocked(savePanel.hasNativeSavePanel).mockReturnValue(true)
    fakeFileHost = {
      open: vi.fn(),
      save: vi.fn(),
      saveAs: vi.fn(),
      openForImport: vi.fn(),
      openAny: vi.fn(),
      exportBinary: vi.fn(),
      writeTo: vi.fn(async (path: string, _bytes: Uint8Array, format?: DocFormat) => ({
        name: path.split('/').pop() ?? path,
        format: format ?? 'hew',
        handle: path,
      })),
    }
    vi.mocked(makeFileHost).mockReturnValue(fakeFileHost)
    ;(mockScene as Record<string, unknown>).save_skp = vi.fn(() => ({ bytes: written, simplified: [], writer_notes: [] }))
    ;(mockScene as Record<string, unknown>).export_skp = vi.fn(() => ({ bytes: written, simplified: [], writer_notes: [] }))
  })

  afterEach(() => {
    vi.mocked(savePanel.hasNativeSavePanel).mockReturnValue(false)
    vi.mocked(makeFileHost).mockReset()
    delete (mockScene as Record<string, unknown>).save_skp
    delete (mockScene as Record<string, unknown>).export_skp
  })

  const fileMenu = (item: string) => {
    fireEvent.click(screen.getByRole('button', { name: /^file$/i }))
    fireEvent.mouseDown(menubar().getByText(item))
  }

  it('Save As writes the format picked in the panel to the path it picked', async () => {
    vi.mocked(savePanel.pickSaveTarget).mockResolvedValue({ path: '/tmp/m.skp', format: 'skp', options: { version: 'skp2017' } })
    await renderAndLoad()
    fileMenu('Save As…')

    await waitFor(() => expect(fakeFileHost.writeTo).toHaveBeenCalledOnce())
    expect(savePanel.pickSaveTarget).toHaveBeenCalledWith('Save As', expect.any(String), savePanel.savePanelFormats('hew'), 'hew')
    expect((mockScene as Record<string, unknown>).save_skp).toHaveBeenCalledWith('skp2017', expect.any(String), undefined)
    expect(fakeFileHost.writeTo).toHaveBeenCalledWith('/tmp/m.skp', written, 'skp2017')
    // A save mints the document's persistent id before writing.
    expect(mockScene.ensure_document_id).toHaveBeenCalled()
    // No in-app format step, no second picker.
    expect(screen.queryByRole('dialog', { name: /^save as$/i })).not.toBeInTheDocument()
    expect(fakeFileHost.saveAs).not.toHaveBeenCalled()
    // Bound to the file it wrote (the mock's saved mark never clears the
    // dirty dot; documentSession.test.ts covers that).
    await waitFor(() => expect(document.title).toMatch(/m\.skp — Hew$/))
  })

  it('keeps an edit made during Save As dirty at the same undo depth and retains recovery', async () => {
    let finishWrite!: (ref: FileRef) => void
    vi.mocked(fakeFileHost.writeTo!).mockImplementationOnce(() => new Promise((resolve) => { finishWrite = resolve }))
    vi.mocked(savePanel.pickSaveTarget).mockResolvedValue({ path: '/tmp/m.hew', format: 'hew', options: {} })
    await renderAndLoad()
    const harness = (window as unknown as {
      __hew_test: { addNodeTag: (kind: string, id: string, path: string[]) => void }
    }).__hew_test

    fileMenu('Save As…')
    await waitFor(() => expect(fakeFileHost.writeTo).toHaveBeenCalledOnce())
    // The mock keeps undo_depth at zero. This change must still invalidate
    // the bytes captured before the host write began.
    act(() => harness.addNodeTag('object', '1', ['after-capture']))
    finishWrite({ name: 'm.hew', format: 'hew', handle: '/tmp/m.hew' })

    await waitFor(() => expect(document.title).toMatch(/m\.hew — Hew$/))
    expect(document.title.startsWith('•')).toBe(true)
    expect(mockScene.mark_saved).not.toHaveBeenCalled()
    expect(recoveryState.clear).not.toHaveBeenCalled()
  })

  it('reports a changed-during-save conflict to the live API after the file write lands', async () => {
    let finishWrite!: (ref: FileRef) => void
    vi.mocked(fakeFileHost.save).mockImplementationOnce(() => new Promise((resolve) => { finishWrite = resolve }))
    await renderAndLoad()
    await waitFor(() => expect(liveBridge.runOp).not.toBeNull())
    const result = liveBridge.runOp!('save', { path: '/tmp/live.hew' })
    await waitFor(() => expect(fakeFileHost.save).toHaveBeenCalledOnce())
    const harness = (window as unknown as {
      __hew_test: { addNodeTag: (kind: string, id: string, path: string[]) => void }
    }).__hew_test
    act(() => harness.addNodeTag('object', '1', ['during-save']))
    finishWrite({ name: 'live.hew', format: 'hew', handle: '/tmp/live.hew' })

    expect(await result).toEqual({
      ok: false,
      refusal: 'save_failed',
      message: 'the file was written, but it is already out of date: the document changed during the save; save again',
    })
    expect(mockScene.mark_saved).not.toHaveBeenCalled()
    expect(recoveryState.clear).not.toHaveBeenCalled()
  })

  it('writes a newer Save only after an older Save has finished', async () => {
    const originalSave = mockScene.save
    const originalAtSavedMark = mockScene.at_saved_mark
    let currentBytes = new Uint8Array([1])
    const finishWrites: Array<(ref: FileRef) => void> = []
    const written: number[] = []
    mockScene.save = () => currentBytes
    vi.mocked(fakeFileHost.save).mockImplementation((bytes) => new Promise((resolve) => {
      finishWrites.push((ref) => { written.push(bytes[0]); resolve(ref) })
    }))
    try {
      await renderAndLoad()
      await waitFor(() => expect(liveBridge.runOp).not.toBeNull())
      const first = liveBridge.runOp!('save', { path: '/tmp/model.hew' })
      await waitFor(() => expect(finishWrites).toHaveLength(1))

      const harness = (window as unknown as {
        __hew_test: { addNodeTag: (kind: string, id: string, path: string[]) => void }
      }).__hew_test
      currentBytes = new Uint8Array([2])
      act(() => harness.addNodeTag('object', '1', ['newer']))
      const second = liveBridge.runOp!('save', { path: '/tmp/model.hew' })
      await act(async () => { await Promise.resolve() })
      const callsBeforeFirstFinished = finishWrites.length

      finishWrites[0]({ name: 'model.hew', format: 'hew', handle: '/tmp/model.hew' })
      await waitFor(() => expect(finishWrites).toHaveLength(2))
      mockScene.mark_saved.mockImplementationOnce(() => { mockScene.at_saved_mark = () => true })
      finishWrites[1]({ name: 'model.hew', format: 'hew', handle: '/tmp/model.hew' })
      expect(await first).toMatchObject({ ok: false, refusal: 'save_failed' })
      expect(await second).toEqual({ ok: true })
      expect(callsBeforeFirstFinished).toBe(1)
      expect(written).toEqual([1, 2])
    } finally {
      mockScene.save = originalSave
      mockScene.at_saved_mark = originalAtSavedMark
    }
  })

  it('does not bind an old save result after New replaces the document in the same Scene', async () => {
    let finishWrite!: (ref: FileRef) => void
    vi.mocked(fakeFileHost.save).mockImplementationOnce(() => new Promise((resolve) => { finishWrite = resolve }))
    await renderAndLoad()
    await waitFor(() => expect(liveBridge.runOp).not.toBeNull())
    const result = liveBridge.runOp!('save', { path: '/tmp/old.hew' })
    await waitFor(() => expect(fakeFileHost.save).toHaveBeenCalledOnce())

    fileMenu('New')
    await waitFor(() => expect(mockScene.load).toHaveBeenCalledOnce())
    finishWrite({ name: 'old.hew', format: 'hew', handle: '/tmp/old.hew' })

    expect(await result).toEqual({
      ok: false,
      refusal: 'save_failed',
      message: 'the file was written, but it is already out of date: another document replaced this one in the window during the save',
    })
    expect(document.title).not.toMatch(/old\.hew/)
    expect(mockScene.mark_saved).not.toHaveBeenCalled()
  })

  describe('what a Save may mark as saved', () => {
    const stale = {
      ok: false,
      refusal: 'save_failed',
      message: 'the file was written, but it is already out of date: the document changed during the save; save again',
    }
    const LIVE_REF: FileRef = { name: 'live.hew', format: 'hew', handle: '/tmp/live.hew' }
    const m = mockScene as Record<string, unknown>
    const KEYS = [
      'object_ids', 'node_locked', 'set_nodes_locked', 'undo_depth', 'busy', 'save',
      'at_saved_mark', 'scene_undo', 'note_document_event', 'document_id', 'ensure_document_id',
      'skp_source', 'commit_skp_save', 'extract_item', 'stamp_library_source',
    ]
    let prior: [string, unknown][] = []

    beforeEach(() => {
      prior = KEYS.map((k) => [k, m[k]])
      // As in the kernel: a mark that is taken reads back as clean.
      mockScene.mark_saved.mockImplementation(() => { mockScene.at_saved_mark = () => true })
    })

    afterEach(() => {
      vi.useRealTimers()
      noteStripGates.length = 0
      itemSummary.value = null
      libraryStandIn.store = null
      tauriMode.on = false
      tauriCore.invoke.mockReset().mockResolvedValue(undefined)
      mockScene.mark_saved.mockReset()
      for (const [k, v] of prior) {
        if (v === undefined) delete m[k]
        else m[k] = v
      }
    })

    const harness = () => (window as unknown as {
      __hew_test: {
        addNodeTag: (kind: string, id: string, path: string[]) => void
        undo: () => void
        selectNodes: (nodes: { kind: string; id: string }[]) => void
        load: (bytes: number[]) => void
      }
    }).__hew_test
    const edit = () => act(() => harness().addNodeTag('object', '1', ['edit']))

    /** A live Save whose host write waits for `finish`. */
    async function pendingSave(ref: FileRef = LIVE_REF) {
      const calls = vi.mocked(fakeFileHost.save).mock.calls.length
      let finishWrite!: (ref: FileRef) => void
      vi.mocked(fakeFileHost.save).mockImplementationOnce(() => new Promise((resolve) => { finishWrite = resolve }))
      await waitFor(() => expect(liveBridge.runOp).not.toBeNull())
      let result!: ReturnType<NonNullable<typeof liveBridge.runOp>>
      await act(async () => { result = liveBridge.runOp!('save', { path: ref.handle as string }) })
      await waitFor(() => expect(fakeFileHost.save).toHaveBeenCalledTimes(calls + 1))
      return { result, finish: () => finishWrite(ref) }
    }

    /** Bind the window to `/tmp/live.hew`, saved and clean. */
    async function savedDocument() {
      await renderAndLoad()
      const save = await pendingSave()
      await act(async () => {
        save.finish()
        expect(await save.result).toEqual({ ok: true })
      })
      await waitFor(() => expect(document.title).toBe('live.hew — Hew'))
    }
    /** From here on the document reads off its saved mark. */
    const leaveSavedMark = () => { mockScene.at_saved_mark = () => false }
    /** An undo that lands on the kernel's saved mark. */
    function undoToMark() {
      mockScene.at_saved_mark = () => true
      m.scene_undo = () => ({ free: () => {} })
      act(() => harness().undo())
    }
    const tick = () => act(async () => { await vi.advanceTimersByTimeAsync(AUTOSAVE_INTERVAL_MS) })
    const snapshotPaths = () => recoveryState.write.mock.calls.map(([, meta]) => (meta as { path: string | null }).path)
    const afterSavedEvent = (then: () => void) => {
      let done = false
      m.note_document_event = vi.fn((kind: string) => {
        if (kind !== 'saved' || done) return
        done = true
        then()
      })
    }
    const staleReplaced = {
      ...stale,
      message: 'the file was written, but it is already out of date: another document replaced this one in the window during the save',
    }

    function lockableObject(locked: boolean) {
      m.object_ids = () => new BigUint64Array([1n])
      m.node_locked = () => locked
      m.set_nodes_locked = vi.fn()
    }

    it('marks the document saved when nothing changed', async () => {
      await renderAndLoad()
      const save = await pendingSave()
      save.finish()

      expect(await save.result).toEqual({ ok: true })
      expect(mockScene.mark_saved).toHaveBeenCalledOnce()
    })

    it('stays unsaved after Edit ▸ Unlock ▸ All while the write is pending', async () => {
      lockableObject(true)
      await renderAndLoad()
      const save = await pendingSave()
      // The undo depth stays at zero: only the change generation can see this.
      fireEvent.click(screen.getByRole('button', { name: /^edit$/i }))
      fireEvent.mouseEnter(menubar().getByText('Unlock'))
      fireEvent.mouseDown(menubar().getByText('All'))
      expect(m.set_nodes_locked).toHaveBeenCalledOnce()
      save.finish()

      expect(await save.result).toEqual(stale)
      expect(mockScene.mark_saved).not.toHaveBeenCalled()
      await waitFor(() => expect(document.title).toMatch(/live\.hew/))
      expect(document.title.startsWith('•')).toBe(true)
    })

    it('stays unsaved after Object Info’s Locked box changes while the write is pending', async () => {
      lockableObject(false)
      await renderAndLoad()
      act(() => harness().selectNodes([{ kind: 'object', id: '1' }]))
      const box = await screen.findByRole('checkbox', { name: /locked/i })
      const save = await pendingSave()
      fireEvent.click(box)
      expect(m.set_nodes_locked).toHaveBeenCalledOnce()
      save.finish()

      expect(await save.result).toEqual(stale)
      expect(mockScene.mark_saved).not.toHaveBeenCalled()
    })

    it('stays unsaved when the undo depth moved without any change being reported', async () => {
      let depth = 0
      m.undo_depth = () => depth
      await renderAndLoad()
      const save = await pendingSave()
      depth = 1
      save.finish()

      expect(await save.result).toEqual(stale)
      expect(mockScene.mark_saved).not.toHaveBeenCalled()
      expect(recoveryState.clear).not.toHaveBeenCalled()
    })

    it.each(['a failed recovery write', 'a busy document'])(
      'is not made out of date by an autosave retrying after %s',
      async (cause) => {
        let busy = false
        m.busy = () => busy
        await renderAndLoad()
        vi.useFakeTimers({ shouldAdvanceTime: true })
        edit()
        const save = await pendingSave()
        if (cause === 'a busy document') busy = true
        else recoveryState.write.mockRejectedValueOnce(new Error('write failed'))
        await act(async () => { await vi.advanceTimersByTimeAsync(AUTOSAVE_INTERVAL_MS) })
        expect(recoveryState.write).toHaveBeenCalledTimes(cause === 'a busy document' ? 0 : 1)
        busy = false
        save.finish()

        expect(await save.result).toEqual({ ok: true })
        expect(mockScene.mark_saved).toHaveBeenCalledOnce()
      },
    )

    it('still clears recovery when the autosave write it waits on fails', async () => {
      let failWrite!: (err: Error) => void
      recoveryState.write.mockImplementationOnce(() => new Promise<void>((_, reject) => { failWrite = reject }))
      await renderAndLoad()
      vi.useFakeTimers({ shouldAdvanceTime: true })
      edit()
      await act(async () => { await vi.advanceTimersByTimeAsync(AUTOSAVE_INTERVAL_MS) })
      expect(recoveryState.write).toHaveBeenCalledOnce()
      const save = await pendingSave()
      // Flushed here, so every clear the save causes is already waiting on
      // the write when it fails.
      await act(async () => {
        save.finish()
        expect(await save.result).toEqual({ ok: true })
      })
      expect(recoveryState.clear).not.toHaveBeenCalled()
      await act(async () => { failWrite(new Error('write failed')) })

      await waitFor(() => expect(recoveryState.clear).toHaveBeenCalled())
    })

    it('keeps the autosave of an edit made right after the saved mark', async () => {
      await renderAndLoad()
      vi.useFakeTimers({ shouldAdvanceTime: true })
      const save = await pendingSave()
      // The first call after the mark that a test can reach: an edit here is
      // newer than the file.
      m.note_document_event = vi.fn((kind: string) => {
        if (kind !== 'saved') return
        mockScene.at_saved_mark = () => false
        harness().addNodeTag('object', '1', ['after-mark'])
      })
      await act(async () => {
        save.finish()
        await save.result
      })
      await act(async () => { await vi.advanceTimersByTimeAsync(AUTOSAVE_INTERVAL_MS) })

      expect(recoveryState.write).toHaveBeenCalledOnce()
    })

    it('stays unsaved after an edit made between serializing and writing', async () => {
      let release!: () => void
      await renderAndLoad()
      await waitFor(() => expect(liveBridge.runOp).not.toBeNull())
      vi.mocked(fakeFileHost.save).mockResolvedValue(LIVE_REF)
      noteStripGates.push(new Promise<void>((resolve) => { release = resolve }))
      let result!: ReturnType<NonNullable<typeof liveBridge.runOp>>
      await act(async () => { result = liveBridge.runOp!('save', { path: '/tmp/live.hew' }) })
      expect(fakeFileHost.save).not.toHaveBeenCalled()
      edit()
      release()

      expect(await result).toEqual(stale)
      expect(mockScene.mark_saved).not.toHaveBeenCalled()
    })

    it('writes in capture order when the older Save is slower to serialize', async () => {
      let release!: () => void
      let current = new Uint8Array([1])
      const writes: number[] = []
      await renderAndLoad()
      await waitFor(() => expect(liveBridge.runOp).not.toBeNull())
      m.save = () => current
      vi.mocked(fakeFileHost.save).mockImplementation(async (bytes) => {
        writes.push(bytes[0])
        return LIVE_REF
      })
      noteStripGates.push(new Promise<void>((resolve) => { release = resolve }))
      let first!: ReturnType<NonNullable<typeof liveBridge.runOp>>
      let second!: ReturnType<NonNullable<typeof liveBridge.runOp>>
      await act(async () => { first = liveBridge.runOp!('save', { path: '/tmp/live.hew' }) })
      current = new Uint8Array([2])
      edit()
      await act(async () => { second = liveBridge.runOp!('save', { path: '/tmp/live.hew' }) })
      await act(async () => { await new Promise((r) => setTimeout(r, 20)) })
      release()
      await act(async () => { await Promise.all([first, second]) })

      expect(writes).toEqual([1, 2])
    })

    it('rewrites the recovery snapshot under the new file after a stale landing', async () => {
      await renderAndLoad()
      vi.useFakeTimers({ shouldAdvanceTime: true })
      const save = await pendingSave()
      edit()
      await tick()
      expect(snapshotPaths()).toEqual([null])
      await act(async () => {
        save.finish()
        await save.result
      })
      await tick()

      expect(snapshotPaths()).toEqual([null, '/tmp/live.hew'])
    })

    it('is not disarmed by an autosave still writing the old binding when a stale save lands', async () => {
      let finishSnapshot!: () => void
      await renderAndLoad()
      vi.useFakeTimers({ shouldAdvanceTime: true })
      const save = await pendingSave()
      edit()
      recoveryState.write.mockImplementationOnce(() => new Promise<void>((resolve) => { finishSnapshot = resolve }))
      await tick()
      await act(async () => {
        save.finish()
        await save.result
      })
      await act(async () => { finishSnapshot() })
      await tick()

      expect(snapshotPaths()).toEqual([null, '/tmp/live.hew'])
    })

    it('rewrites the .skp recovery source for the new file after a stale landing', async () => {
      const before = new Uint8Array([1])
      const after = new Uint8Array([2])
      let source = before
      m.skp_source = () => source
      m.commit_skp_save = () => { source = after }
      await renderAndLoad()
      vi.useFakeTimers({ shouldAdvanceTime: true })
      const save = await pendingSave({ name: 'live.skp', format: 'skp2026', handle: '/tmp/live.skp' })
      edit()
      await tick()
      await act(async () => {
        save.finish()
        await save.result
      })
      await tick()

      expect(recoveryState.writeSource.mock.calls.at(-1)?.[0]).toBe(after)
    })

    it('stays unsaved after a stale landing even when undo reaches the old saved mark', async () => {
      await savedDocument()
      leaveSavedMark()
      edit()
      const save = await pendingSave()
      edit()
      await act(async () => {
        save.finish()
        await save.result
      })
      undoToMark()

      expect(document.title).toBe('• live.hew — Hew')
      // The next save that lands whole clears the reason.
      const again = await pendingSave()
      await act(async () => {
        again.finish()
        expect(await again.result).toEqual({ ok: true })
      })
      expect(document.title).toBe('live.hew — Hew')
    })

    it('stays unsaved after a stale Library write-through, even at the old saved mark', async () => {
      tauriMode.on = true
      const none = async () => []
      libraryStandIn.store = {
        available: () => true,
        list: none,
        write: async () => {},
        read: async () => new Uint8Array(),
        nameForPath: async () => null,
        folderInfo: async () => ({ path: null, kind: 'folder' }),
        readThumbnail: async () => null,
        writeThumbnail: async () => {},
        readSources: async () => null,
        readSourceCache: async () => null,
        editingNames: none,
        capabilities: () => ({ canReveal: false, canChooseFolder: false, canDownload: false }),
        subscribe: () => () => {},
        subscribeSources: () => () => {},
      }
      m.object_ids = () => new BigUint64Array([1n])
      m.extract_item = () => new Uint8Array([5])
      m.stamp_library_source = vi.fn()
      await savedDocument()
      itemSummary.value = { doc_attrs: {} }
      let finishWrite!: (ref: FileRef) => void
      vi.mocked(fakeFileHost.save).mockImplementationOnce(() => new Promise((resolve) => { finishWrite = resolve }))
      const calls = vi.mocked(fakeFileHost.save).mock.calls.length
      act(() => harness().selectNodes([{ kind: 'object', id: '1' }]))
      fireEvent.click(await screen.findByRole('button', { name: /save to library/i }))
      const name = await screen.findByRole('textbox', { name: /item name/i })
      fireEvent.keyDown(name, { key: 'Enter' })
      await waitFor(() => expect(fakeFileHost.save).toHaveBeenCalledTimes(calls + 1))
      leaveSavedMark()
      edit()
      await act(async () => { finishWrite(LIVE_REF) })
      undoToMark()

      expect(document.title).toBe('• live.hew — Hew')
    })

    it('does not answer ok when an edit lands after the mark but before the save returns', async () => {
      await renderAndLoad()
      const save = await pendingSave()
      afterSavedEvent(() => { leaveSavedMark(); harness().addNodeTag('object', '1', ['late']) })
      await act(async () => {
        save.finish()
        await save.result
      })

      expect(await save.result).toEqual(stale)
    })

    it('does not answer ok when the document is replaced before the save returns', async () => {
      await renderAndLoad()
      const save = await pendingSave()
      afterSavedEvent(() => { harness().load([]) })
      await act(async () => {
        save.finish()
        await save.result
      })

      expect(await save.result).toEqual(staleReplaced)
    })

    it('answers ok when nothing changed, even as the new document id is reported', async () => {
      tauriMode.on = true
      let id: string | undefined
      m.document_id = () => id
      m.ensure_document_id = () => (id = '11111111-0000-4000-8000-000000000000')
      tauriCore.invoke.mockImplementation(async (cmd: string) => {
        if (cmd === 'set_document_id') await new Promise((r) => setTimeout(r, 20))
        return undefined
      })
      await renderAndLoad()
      const save = await pendingSave()
      save.finish()

      expect(await save.result).toEqual({ ok: true })
      expect(tauriCore.invoke).toHaveBeenCalledWith('set_document_id', { id })
    })

    it('does not let New continue on a Save As that an edit overtook', async () => {
      vi.mocked(savePanel.pickSaveTarget).mockResolvedValue({ path: '/tmp/m.hew', format: 'hew', options: {} })
      await renderAndLoad()
      leaveSavedMark()
      edit()
      afterSavedEvent(() => { leaveSavedMark(); harness().addNodeTag('object', '1', ['late']) })
      const loads = mockScene.load.mock.calls.length
      fileMenu('New')
      const dialog = await screen.findByRole('dialog', { name: /unsaved changes/i })
      fireEvent.click(within(dialog).getByRole('button', { name: /^save/i }))
      await waitFor(() => expect(m.note_document_event).toHaveBeenCalledWith('saved', 'm.hew', '/tmp/m.hew', 'hew'))
      await act(async () => { await new Promise((r) => setTimeout(r, 20)) })

      expect(mockScene.load.mock.calls.length).toBe(loads)
    })

    /** A dirty document whose autosave is still writing when an undo to the
     * saved mark starts the clear that waits on it. */
    async function clearWaitingOnAutosave() {
      let finishSnapshot!: () => void
      recoveryState.write.mockImplementationOnce(() => new Promise<void>((resolve) => { finishSnapshot = resolve }))
      await renderAndLoad()
      vi.useFakeTimers({ shouldAdvanceTime: true })
      leaveSavedMark()
      edit()
      await tick()
      expect(recoveryState.write).toHaveBeenCalledOnce()
      undoToMark()
      expect(recoveryState.clear).not.toHaveBeenCalled()
      return () => finishSnapshot()
    }

    it('clears recovery when a later change leaves the document clean', async () => {
      const finishSnapshot = await clearWaitingOnAutosave()
      undoToMark()
      await act(async () => { finishSnapshot() })

      await waitFor(() => expect(recoveryState.clear).toHaveBeenCalled())
    })

    it('keeps recovery for an edit React has not rendered yet', async () => {
      const finishSnapshot = await clearWaitingOnAutosave()
      await act(async () => {
        leaveSavedMark()
        harness().addNodeTag('object', '1', ['unrendered'])
        finishSnapshot()
        // The waiting clear runs here, before this scope renders the edit.
        for (let i = 0; i < 10; i++) await Promise.resolve()
      })
      await act(async () => {})

      expect(recoveryState.clear).not.toHaveBeenCalled()
    })

    /** A saved, then edited, document that revert can read back. */
    async function revertable() {
      tauriCore.invoke.mockImplementation(async (cmd: string) => (cmd === 'read_file' ? new ArrayBuffer(1) : undefined))
      await savedDocument()
      leaveSavedMark()
      edit()
      await waitFor(() => expect(document.title.startsWith('•')).toBe(true))
    }
    const reads = () => tauriCore.invoke.mock.calls.filter(([cmd]) => cmd === 'read_file').length

    it('reverts only after a pending save, and then finds nothing to revert', async () => {
      await revertable()
      const save = await pendingSave()
      const loads = mockScene.load.mock.calls.length
      let reverted!: ReturnType<NonNullable<typeof liveBridge.runOp>>
      await act(async () => { reverted = liveBridge.runOp!('revert', {}) })
      await act(async () => { await new Promise((r) => setTimeout(r, 20)) })
      expect(reads()).toBe(0)
      // Awaited outside `act`, which would hold back the render it reads.
      await act(async () => { save.finish() })

      expect(await reverted).toMatchObject({ ok: false, message: 'There is nothing to revert.' })
      expect(reads()).toBe(0)
      expect(mockScene.load.mock.calls.length).toBe(loads)
    })

    it('cancels a revert when a save wrote the file during its read', async () => {
      await revertable()
      let finishRead!: (bytes: ArrayBuffer) => void
      tauriCore.invoke.mockImplementation((cmd: string) =>
        cmd === 'read_file' ? new Promise<ArrayBuffer>((r) => { finishRead = r }) : Promise.resolve(undefined))
      const loads = mockScene.load.mock.calls.length
      let reverted!: ReturnType<NonNullable<typeof liveBridge.runOp>>
      await act(async () => { reverted = liveBridge.runOp!('revert', {}) })
      await waitFor(() => expect(reads()).toBe(1))
      const save = await pendingSave()
      // Stale, so the document is still dirty and bound to the same file.
      edit()
      await act(async () => {
        finishRead(new ArrayBuffer(1))
        await new Promise((r) => setTimeout(r, 20))
        save.finish()
      })

      expect(await reverted).toMatchObject({
        ok: false,
        message: 'Revert canceled: the document changed while the file was being read.',
      })
      expect(mockScene.load.mock.calls.length).toBe(loads)
    })

    it('opens a path only after a pending save', async () => {
      await revertable()
      const save = await pendingSave()
      let opened!: ReturnType<NonNullable<typeof liveBridge.runOp>>
      await act(async () => { opened = liveBridge.runOp!('open', { path: '/tmp/live.hew' }) })
      await act(async () => { await new Promise((r) => setTimeout(r, 20)) })
      expect(reads()).toBe(0)
      await act(async () => { save.finish() })
      await act(async () => { await opened })

      expect(reads()).toBe(1)
    })

    it('reports why an open failed, with the version a newer file needs', async () => {
      await revertable()
      const defaultLoad = mockScene.load
      mockScene.load = vi.fn(() => {
        throw new Error('UnsupportedVersion: this file needs Hew 9.9.0 or later')
      })
      try {
        let opened!: ReturnType<NonNullable<typeof liveBridge.runOp>>
        await act(async () => { opened = liveBridge.runOp!('open', { path: '/tmp/newer.hew' }) })
        const result = await opened
        expect(result).toMatchObject({ ok: false, refusal: 'load_failed' })
        expect((result as { message: string }).message).toContain('This file needs Hew 9.9.0 or later. Update Hew and try again.')
      } finally {
        mockScene.load = defaultLoad
      }
    })
  })

  it('Export writes the format picked in the panel to the path it picked', async () => {
    vi.mocked(savePanel.pickSaveTarget).mockResolvedValue({ path: '/tmp/e.skp', format: 'skp', options: { version: 'skp2017' } })
    await renderAndLoad()
    fileMenu('Export…')

    await waitFor(() => expect(fakeFileHost.writeTo).toHaveBeenCalledOnce())
    const [title, , formats, initial] = vi.mocked(savePanel.pickSaveTarget).mock.calls[0]
    expect([title, initial]).toEqual(['Export', 'glb'])
    expect(formats.map((f) => f.id)).toEqual(['glb', 'stl', '3mf', 'usdz', 'svg', 'skp'])
    expect((mockScene as Record<string, unknown>).export_skp).toHaveBeenCalledWith('skp2017', expect.any(String))
    expect(fakeFileHost.writeTo).toHaveBeenCalledWith('/tmp/e.skp', written)
    expect(screen.queryByRole('dialog', { name: /^export$/i })).not.toBeInTheDocument()
    expect(fakeFileHost.exportBinary).not.toHaveBeenCalled()
  })

  it('a 2023 choice in Save As reaches the writer as skp2023', async () => {
    vi.mocked(savePanel.pickSaveTarget).mockResolvedValue({ path: '/tmp/m.skp', format: 'skp', options: { version: 'skp2023' } })
    await renderAndLoad()
    fileMenu('Save As…')

    await waitFor(() => expect(fakeFileHost.writeTo).toHaveBeenCalledOnce())
    expect((mockScene as Record<string, unknown>).save_skp).toHaveBeenCalledWith('skp2023', expect.any(String), undefined)
    expect(fakeFileHost.writeTo).toHaveBeenCalledWith('/tmp/m.skp', written, 'skp2023')
  })

  it('a 2023 choice in Export reaches the writer as skp2023', async () => {
    vi.mocked(savePanel.pickSaveTarget).mockResolvedValue({ path: '/tmp/e.skp', format: 'skp', options: { version: 'skp2023' } })
    await renderAndLoad()
    fileMenu('Export…')

    await waitFor(() => expect(fakeFileHost.writeTo).toHaveBeenCalledOnce())
    expect((mockScene as Record<string, unknown>).export_skp).toHaveBeenCalledWith('skp2023', expect.any(String))
  })

  it('a SketchUp answer with no version means 2027, never by content', async () => {
    vi.mocked(savePanel.pickSaveTarget).mockResolvedValue({ path: '/tmp/e.skp', format: 'skp', options: {} })
    await renderAndLoad()
    fileMenu('Export…')

    await waitFor(() => expect(fakeFileHost.writeTo).toHaveBeenCalledOnce())
    expect((mockScene as Record<string, unknown>).export_skp).toHaveBeenCalledWith('skp2027', expect.any(String))
  })

  it('a second Export starts at the version of the first', async () => {
    vi.mocked(savePanel.pickSaveTarget).mockResolvedValue({ path: '/tmp/e.skp', format: 'skp', options: { version: 'skp2021' } })
    await renderAndLoad()
    fileMenu('Export…')
    await waitFor(() => expect(fakeFileHost.writeTo).toHaveBeenCalledOnce())
    const versionOf = (call: number): unknown => {
      const formats = vi.mocked(savePanel.pickSaveTarget).mock.calls[call][2]
      return formats.find((f) => f.id === 'skp')?.options?.[0]
    }
    // The first Export offers the document's own version (a new document: 2027).
    expect(versionOf(0)).toMatchObject({ id: 'version', value: 'skp2027' })

    fileMenu('Export…')
    await waitFor(() => expect(savePanel.pickSaveTarget).toHaveBeenCalledTimes(2))
    expect(versionOf(1)).toMatchObject({ id: 'version', value: 'skp2021' })
  })

  it('a panel that could not be shown says so rather than passing for a cancel', async () => {
    vi.mocked(savePanel.pickSaveTarget).mockRejectedValue('the save panel needs the main thread')
    await renderAndLoad()
    fileMenu('Save As…')
    expect(await screen.findByText(/Save As failed: .*main thread/)).toBeInTheDocument()
    fileMenu('Export…')
    expect(await screen.findByText(/Export failed: .*main thread/)).toBeInTheDocument()
    expect(fakeFileHost.writeTo).not.toHaveBeenCalled()
  })

  it('Export to a stream release lists what the older format left out', async () => {
    vi.mocked(savePanel.pickSaveTarget).mockResolvedValue({ path: '/tmp/e.skp', format: 'skp', options: { version: 'skp2018' } })
    ;(mockScene as Record<string, unknown>).export_skp = vi.fn(() => ({
      bytes: written,
      simplified: [],
      writer_notes: ['a text is anchored to an entity the file does not hold and is left out'],
    }))
    await renderAndLoad()
    fileMenu('Export…')

    const notice = await screen.findByTestId('skp-loss-notice')
    expect(notice).toHaveTextContent('left out')
    expect(notice).toHaveTextContent('a text is anchored to an entity')
    expect((mockScene as Record<string, unknown>).export_skp).toHaveBeenCalledWith('skp2018', expect.any(String))
  })

  it.each(['skp8', 'skp3', 'skp2013'] as const)(
    'Export to release %s passes the release through as its own target',
    async (format) => {
      vi.mocked(savePanel.pickSaveTarget).mockResolvedValue({ path: '/tmp/e.skp', format: 'skp', options: { version: format } })
      ;(mockScene as Record<string, unknown>).export_skp = vi.fn(() => ({
        bytes: written,
        simplified: [],
        writer_notes: [],
      }))
      await renderAndLoad()
      fileMenu('Export…')
      await waitFor(() =>
        expect((mockScene as Record<string, unknown>).export_skp).toHaveBeenCalledWith(format, expect.any(String)),
      )
    },
  )

  describe('a recovered .skp document takes its version from the source blob', () => {
    const blob = new Uint8Array([5, 5, 5])
    const sceneClass = mockScene as unknown as { constructor: unknown }
    let answer: string
    beforeEach(() => {
      answer = 'skp2023'
      sceneClass.constructor = { skp_source_container: vi.fn(() => answer) }
    })
    afterEach(() => {
      delete (sceneClass as { constructor?: unknown }).constructor
    })

    async function recoverWith(format: string, source: Uint8Array | null): Promise<void> {
      const meta = { version: 1 as const, savedAt: Date.now(), name: 'house', path: '/tmp/house.skp' }
      recoveryState.listings = [{ slot: 'gone', meta: { ...meta, format } }]
      recoveryState.claim.mockResolvedValue({ bytes: new Uint8Array([1]), meta: { ...meta, format }, source })
      vi.mocked(savePanel.pickSaveTarget).mockResolvedValue(null)
      await renderAndLoad()
      const dialog = await screen.findByRole('dialog', { name: /recover unsaved document/i })
      await act(async () => {
        fireEvent.click(within(dialog).getByRole('button', { name: /^recover/i }))
      })
      await waitFor(() => expect(recoveryState.adopt).toHaveBeenCalled())
    }
    const savePanelFormat = async (): Promise<unknown> => {
      fileMenu('Save As…')
      await waitFor(() => expect(savePanel.pickSaveTarget).toHaveBeenCalled())
      const [, , formats, initial] = vi.mocked(savePanel.pickSaveTarget).mock.calls[0]
      return { initial, version: formats.find((f) => f.id === 'skp')?.options?.[0] }
    }

    it('the blob names the version, over what the record says', async () => {
      await recoverWith('skp2026', blob)
      expect(await savePanelFormat()).toMatchObject({ initial: 'skp', version: { value: 'skp2023' } })
    })

    it('a blob that does not parse leaves the recorded format', async () => {
      answer = ''
      await recoverWith('skp2017', blob)
      expect(await savePanelFormat()).toMatchObject({ initial: 'skp', version: { value: 'skp2017' } })
    })

    it('no blob leaves the recorded format; an old skp2026 record reads as the year 2026', async () => {
      await recoverWith('skp2026', null)
      expect(await savePanelFormat()).toMatchObject({ initial: 'skp', version: { value: 'skp2026' } })
    })

    it('a Hew document never consults the blob', async () => {
      await recoverWith('hew', blob)
      expect(await savePanelFormat()).toMatchObject({ initial: 'hew' })
      expect((sceneClass.constructor as { skp_source_container: ReturnType<typeof vi.fn> }).skp_source_container).not.toHaveBeenCalled()
    })
  })

  describe('the live save with the deprecated compat flag', () => {
    const save = async (args: Record<string, unknown>) => {
      vi.mocked(fakeFileHost.save).mockImplementation(async (_b, ref) => ref)
      await renderAndLoad()
      await waitFor(() => expect(liveBridge.runOp).not.toBeNull())
      return liveBridge.runOp!('save', args)
    }
    const saveSkp = () => (mockScene as Record<string, unknown>).save_skp

    it('by-content skp plus compat writes skp2026', async () => {
      // (the mock's saved mark never clears, so the reply itself is not asserted)
      await save({ path: '/tmp/c.skp', format: 'skp', compat: true })
      expect(saveSkp()).toHaveBeenCalledWith('skp2026', expect.any(String), false)
      expect(vi.mocked(fakeFileHost.save).mock.calls[0][1]).toMatchObject({ format: 'skp2026' })
    })

    it('a named year has no compat effect: the year is written', async () => {
      await save({ path: '/tmp/c.skp', format: 'skp2023', compat: true })
      expect(saveSkp()).toHaveBeenCalledWith('skp2023', expect.any(String), false)
    })

    it('compat with Hew or an older version is refused as before', async () => {
      expect(await save({ path: '/tmp/c.skp', format: 'skp2017', compat: true })).toMatchObject({ ok: false, refusal: 'format_mismatch' })
      expect(saveSkp()).not.toHaveBeenCalled()
    })

    it('compat on a copy writes skp2026 and does not rebind the document', async () => {
      expect(await save({ path: '/tmp/c.skp', format: 'skp', compat: true, copy: true })).toEqual({ ok: true, simplified: [], writer_notes: [] })
      expect(saveSkp()).toHaveBeenCalledWith('skp2026', expect.any(String), false)
    })
  })

  it('a canceled panel writes nothing', async () => {
    vi.mocked(savePanel.pickSaveTarget).mockResolvedValue(null)
    await renderAndLoad()
    fileMenu('Save As…')
    await waitFor(() => expect(savePanel.pickSaveTarget).toHaveBeenCalledOnce())
    fileMenu('Export…')
    await waitFor(() => expect(savePanel.pickSaveTarget).toHaveBeenCalledTimes(2))
    expect(fakeFileHost.writeTo).not.toHaveBeenCalled()
    expect(fakeFileHost.saveAs).not.toHaveBeenCalled()
    expect(fakeFileHost.exportBinary).not.toHaveBeenCalled()
  })
})

// ---------------------------------------------------------------------------
// App — Object Info links: a tag chip or a Materials-row entry goes through
// revealInTray, which opens the collapsed pane and selects the target in it.
// ---------------------------------------------------------------------------

describe('App — revealInTray (Object Info tag chips and Materials row)', () => {
  const saved = {
    top: mockScene.top_level_nodes,
    objectIds: mockScene.object_ids,
    objectName: mockScene.object_name,
    nodeTags: mockScene.node_tags,
    materialIds: mockScene.material_ids,
    materialInfo: mockScene.material_info,
    objectMaterials: mockScene.object_materials,
  }
  const scrolled = vi.fn()
  const originalScroll = Element.prototype.scrollIntoView

  beforeEach(() => {
    vi.clearAllMocks()
    setTrayLayout(DEFAULT_TRAY_LAYOUT) // Tags and Materials start collapsed
    Element.prototype.scrollIntoView = scrolled
    mockScene.top_level_nodes = () => [{ kind: 'object', id: 1n }]
    mockScene.object_ids = () => new BigUint64Array([1n])
    mockScene.object_name = () => 'Beam'
    mockScene.node_tags = () => ['Structure/Roof']
    mockScene.material_ids = () => new BigUint64Array([10n])
    mockScene.material_info = ((id: bigint) =>
      id === 10n
        ? { name: () => 'Oak', r: () => 200, g: () => 150, b: () => 100, a: () => 255, has_texture: () => false, has_pbr: () => false, metallic: () => 0, roughness: () => 1, world_w: () => 1, world_h: () => 1 }
        : undefined) as unknown as typeof mockScene.material_info
    mockScene.object_materials = () => new BigUint64Array([10n])
  })

  afterEach(() => {
    mockScene.top_level_nodes = saved.top
    mockScene.object_ids = saved.objectIds
    mockScene.object_name = saved.objectName
    mockScene.node_tags = saved.nodeTags
    mockScene.material_ids = saved.materialIds
    mockScene.material_info = saved.materialInfo
    mockScene.object_materials = saved.objectMaterials
    Element.prototype.scrollIntoView = originalScroll
  })

  const sectionHeader = (name: RegExp) => screen.getByRole('button', { name })

  it('a tag chip opens the collapsed Tags pane, expands the parents, and selects the tag row', async () => {
    await renderAndLoad()
    fireEvent.click(screen.getByText('Beam')) // select the object in the Outliner
    expect(sectionHeader(/^tags$/i).getAttribute('aria-expanded')).toBe('false')

    fireEvent.click(screen.getByText('Structure / Roof'))

    expect(sectionHeader(/^tags$/i).getAttribute('aria-expanded')).toBe('true')
    const row = (await screen.findByText('Roof')).closest('[data-active]') as HTMLElement
    expect(row.dataset.active).toBe('true')
    expect(scrolled).toHaveBeenCalled()
  })

  it('a Materials-row entry opens the collapsed Materials pane and makes that material the current one without picking Paint', async () => {
    await renderAndLoad()
    fireEvent.click(screen.getByText('Beam'))
    expect(sectionHeader(/^materials$/i).getAttribute('aria-expanded')).toBe('false')

    fireEvent.click(within(screen.getByTestId('object-info-materials')).getByText('Oak'))

    expect(sectionHeader(/^materials$/i).getAttribute('aria-expanded')).toBe('true')
    const swatch = await screen.findByTitle('Oak')
    expect(swatch.style.borderColor).toContain('accent-base')
    expect(scrolled).toHaveBeenCalled()
    // Selecting here does not switch tools the way picking in the palette does.
    expect(screen.getByTitle('Rectangle (R)')).toBeInTheDocument()
    expect(vi.mocked(Viewport).mock.calls.at(-1)?.[0]).toMatchObject({ activeTool: 'Select' })
  })
})

describe('App — native Smooth check marks after a refused level', () => {
  // The menu push under test loads `invoke` with a dynamic import. Under load,
  // vitest has handed such imports the REAL @tauri-apps/api/core module
  // instead of the mocked one (the mock factory above is async), and the real
  // invoke goes to `window.__TAURI_INTERNALS__.invoke`. Providing that bridge
  // as well routes either module to the same recorder, so no sync is lost
  // whichever one the import resolves to.
  beforeAll(() => {
    ;(window as unknown as Record<string, unknown>).__TAURI_INTERNALS__ = {
      invoke: (cmd: string, args?: unknown) => nativeMenu.invoke(cmd, args),
    }
  })
  afterAll(() => {
    delete (window as unknown as Record<string, unknown>).__TAURI_INTERNALS__
  })

  // The app sends menu pushes in the order it makes them (they share one
  // import of `invoke`), but the first one waits for that import. The tests
  // let it finish before acting, so a count of pushes is not taken while
  // earlier ones are still on their way.
  const pushesLanded = () => act(async () => { await vi.dynamicImportSettled() })

  afterEach(() => {
    nativeMenu.on = false
    nativeMenu.menuAction = null
    nativeMenu.invoke.mockClear()
  })

  // A native menu click moves no focus in the page, so a search box that had
  // it still has it when the action arrives.
  it('Select None from the native menu clears the selection while the Outliner filter has focus', async () => {
    const m = mockScene as unknown as Record<string, unknown>
    const prior = { object_ids: m.object_ids }
    m.object_ids = vi.fn(() => BigUint64Array.from([1n]))
    nativeMenu.on = true
    try {
      await renderAndLoad()
      await pushesLanded()
      await waitFor(() => expect(nativeMenu.menuAction).not.toBeNull(), { timeout: 15_000 })
      act(() => window.__hew_test!.selectObjects(['1']))
      await waitFor(() => expect(window.__hew_test!.getSelection()).toHaveLength(1))
      const filter = screen.getByRole('textbox', { name: 'Filter outliner' })
      act(() => filter.focus())

      // In a rename field the action still leaves the selection alone.
      const other = document.body.appendChild(document.createElement('input'))
      act(() => other.focus())
      act(() => nativeMenu.menuAction!({ payload: 'edit-select-none' }))
      expect(window.__hew_test!.getSelection()).toHaveLength(1)
      other.remove()

      act(() => filter.focus())
      expect(filter).toHaveFocus()
      act(() => nativeMenu.menuAction!({ payload: 'edit-select-none' }))
      await waitFor(() => expect(window.__hew_test!.getSelection()).toHaveLength(0))
      expect(filter).toHaveFocus()
    } finally {
      Object.assign(m, prior)
    }
  }, 60_000)

  it('re-pushes the menu state with the previous level checked when Smooth is refused', async (ctx) => {
    requiresPreview(ctx, 'smooth')
    const m = mockScene as unknown as Record<string, unknown>
    const prior = { object_ids: m.object_ids, smooth_level: m.smooth_level, set_smooth_level: m.set_smooth_level }
    m.object_ids = vi.fn(() => BigUint64Array.from([1n]))
    m.smooth_level = vi.fn(() => 1)
    m.set_smooth_level = vi.fn(() => { throw new Error('AmountOutOfRange: cage too dense') })
    nativeMenu.on = true
    try {
      await renderAndLoad()
      await pushesLanded()
      act(() => window.__hew_test!.selectObjects(['1']))
      const syncs = () => nativeMenu.invoke.mock.calls.filter((c) => c[0] === 'sync_menu_state')
      // The selection's own push must be in before the count is taken: it
      // already carries the old level, so counted later it would pass for the
      // push that follows the refusal.
      await waitFor(() => {
        const push = syncs()[syncs().length - 1]?.[1] as { enabled: Record<string, boolean> } | undefined
        // The history tells a push that arrived late from one that never did.
        const history = syncs().map((c) => (c[1] as { enabled: Record<string, boolean> }).enabled['object-smooth-2'])
        expect(push?.enabled['object-smooth-2'], `Smooth enabled, push by push: ${history.join(', ')}`).toBe(true)
      }, { timeout: 15_000 })
      await pushesLanded()
      const before = syncs().length

      // The native item arrives as a menu-action event, after muda has
      // already toggled the clicked check mark.
      await waitFor(() => expect(nativeMenu.menuAction).not.toBeNull(), { timeout: 15_000 })
      act(() => nativeMenu.menuAction!({ payload: 'smooth-3' }))

      await waitFor(() => expect(syncs().length).toBeGreaterThan(before), { timeout: 15_000 })
      const last = syncs()[syncs().length - 1][1] as { checked: Record<string, boolean> }
      expect(last.checked['object-smooth-1']).toBe(true)
      expect(last.checked['object-smooth-3']).toBe(false)
    } finally {
      Object.assign(m, prior)
    }
    // A full render plus three round trips through the native menu: under
    // a loaded machine the default 5 s is not enough.
  }, 20_000)

  it('enables Soften Edges… only for a directly selected solid, while Smooth stays open for any object', async () => {
    const m = mockScene as unknown as Record<string, unknown>
    const prior = { object_ids: m.object_ids, smooth_level: m.smooth_level, object_solid: m.object_solid, health_report_json: m.health_report_json }
    m.object_ids = vi.fn(() => BigUint64Array.from([1n]))
    m.smooth_level = vi.fn(() => 0)
    // Object Info's Geometry row reads the health report for a non-solid object.
    m.health_report_json = () => '{"rows":[],"families":[],"counts":{}}'
    nativeMenu.on = true
    try {
      for (const solid of [true, false]) {
        m.object_solid = vi.fn(() => solid)
        nativeMenu.invoke.mockClear()
        const { unmount } = render(<App />)
        await waitFor(() => screen.getByTitle('Rectangle (R)'), { timeout: 2000 })
        await pushesLanded()
        act(() => window.__hew_test!.selectObjects(['1']))
        await waitFor(() => {
          const calls = nativeMenu.invoke.mock.calls.filter((c) => c[0] === 'sync_menu_state')
          const last = calls[calls.length - 1]?.[1] as { enabled: Record<string, boolean> } | undefined
          expect(last?.enabled['object-smooth-2']).toBe(true)
          expect(last?.enabled['object-soften-edges']).toBe(solid)
        }, { timeout: 15_000 })
        unmount()
      }
    } finally {
      Object.assign(m, prior)
    }
    // Two full renders in a loop: the default 5 s test timeout and the
    // 1 s waitFor are too tight on a loaded machine.
  }, 20_000)
})

describe('App — the bus enters and leaves the user context (hew.view.enter / exit / exit_all)', () => {
  beforeEach(() => {
    vi.clearAllMocks()
    Element.prototype.scrollIntoView = vi.fn()
  })

  function latestViewportProps(): {
    onSessionChange?: (frames: { node: { kind: string; id: bigint }; label: string }[]) => void
    onEnterContext?: (node: { kind: string; id: bigint }) => void
    apiRef?: { current: Record<string, unknown> | null }
  } {
    const calls = vi.mocked(Viewport).mock.calls
    return calls[calls.length - 1][0] as never
  }

  /** Applies directives the way the live bridge does after a dispatch. */
  async function applyDirectives(json: string): Promise<void> {
    const { applyPendingViewDirectives, directiveTargets } = await import('./api/liveBridge')
    const deps = liveBridge.deps as Parameters<typeof directiveTargets>[0]
    act(() => {
      applyPendingViewDirectives(json, directiveTargets(deps))
    })
  }

  /** Applies several directive batches back to back in ONE act(), so no
   *  render runs between them: the bridge does not flush React between two
   *  websocket frames either. */
  async function applyDirectivesUnflushed(jsons: string[]): Promise<void> {
    const { applyPendingViewDirectives, directiveTargets } = await import('./api/liveBridge')
    const deps = liveBridge.deps as Parameters<typeof directiveTargets>[0]
    act(() => {
      for (const json of jsons) applyPendingViewDirectives(json, directiveTargets(deps))
    })
  }

  /** A viewport API whose sessions are real enough to follow: `open` and
   *  `close` keep a stack the way the kernel's would and report it through
   *  `onSessionChange`, as the real Viewport does. */
  function sessionViewport(opts: { armed?: boolean; refuseInstances?: boolean; refuseGroups?: boolean; history?: { depth: number } } = {}) {
    let armed = opts.armed === true
    let stack: { kind: string; id: bigint }[] = []
    const report = () => {
      latestViewportProps().onSessionChange?.(
        stack.map((node) => ({ node, label: `${node.kind} ${node.id}` })),
      )
    }
    const runOpenGroupSession = vi.fn((id: bigint) => {
      // The kernel declines the group (a toast in the real window).
      if (opts.refuseGroups === true) return { refused: { name: 'enter_refused', detail: { code: 'ExplodeSessionOpen' } } }
      stack = [...stack, { kind: 'group', id }]
      // Opening a session is a history step.
      if (opts.history !== undefined) opts.history.depth++
      report()
      return { ok: true }
    })
    const runCloseInnermostSession = vi.fn(() => {
      stack = stack.slice(0, -1)
      report()
      return true
    })
    // An instance a session cannot take (unevenly scaled, or placed in a
    // group elsewhere): the fallback pushes it as an in-context entry through
    // the viewport's own callback.
    const runOpenExplodeSessionOrFallback = vi.fn((_id: bigint, frame: { kind: string; id: bigint }) => {
      // A nested definition on an instance no session can take: the window
      // toasts and enters nothing.
      if (opts.refuseInstances === true) return { refused: { name: 'nested_component_in_context' } }
      latestViewportProps().onEnterContext?.(frame)
      return { ok: true }
    })
    // The app's own Undo: takes back the last step, which closes the session.
    const runUndo = vi.fn(() => {
      if (opts.history !== undefined) opts.history.depth--
      stack = stack.slice(0, -1)
      report()
    })
    const api = {
      runUndo,
      sessionStack: () => [...stack],
      sessionMembers: () => null,
      hasArmedGesture: () => armed,
      runOpenGroupSession,
      runCloseInnermostSession,
      runOpenExplodeSessionOrFallback,
    }
    act(() => {
      const ref = latestViewportProps().apiRef
      if (ref !== undefined) ref.current = api
    })
    return {
      runUndo,
      runOpenGroupSession,
      runCloseInnermostSession,
      runOpenExplodeSessionOrFallback,
      setArmed: (next: boolean) => {
        armed = next
      },
    }
  }

  /** Group 50 holds the mirrored instance 60. */
  async function withNestedInstance(run: () => Promise<void>): Promise<void> {
    const prior = mockScene.node_parent
    mockScene.node_parent = vi.fn((kind: number, id: bigint) =>
      kind === 2 && id === 60n ? 50n : undefined,
    )
    try {
      await run()
    } finally {
      mockScene.node_parent = prior
    }
  }

  const enterMirrored = '[{"kind":"enter_context","path":[],"leaf":{"kind":"instance","id":"60"}}]'

  it('enter_context for a mirrored instance inside a group opens the group, then the instance with itself as the fallback, and selects it', async () => {
    await withNestedInstance(async () => {
      await renderAndLoad()
      const { runOpenGroupSession, runOpenExplodeSessionOrFallback } = sessionViewport()
      await applyDirectives(enterMirrored)
      expect(runOpenGroupSession).toHaveBeenCalledWith(50n)
      expect(runOpenExplodeSessionOrFallback).toHaveBeenCalledWith(60n, { kind: 'instance', id: 60n })
      expect(runOpenGroupSession.mock.invocationCallOrder[0]).toBeLessThan(
        runOpenExplodeSessionOrFallback.mock.invocationCallOrder[0],
      )
      expect(window.__hew_test!.getSelection()).toEqual([{ kind: 'instance', id: '60' }])
      // The Scene hears the fallback entry in the same call stack.
      expect(mockScene.set_ui_context).toHaveBeenLastCalledWith('[{"kind":"instance","id":"60"}]')
    })
  })

  it('an entry the window declines part way is refused, and the group it opened closes again', async () => {
    await withNestedInstance(async () => {
      await renderAndLoad()
      const { runOpenGroupSession, runCloseInnermostSession } = sessionViewport({ refuseInstances: true })
      const { applyPendingViewDirectives, directiveTargets } = await import('./api/liveBridge')
      const deps = liveBridge.deps as Parameters<typeof directiveTargets>[0]
      let refused: unknown
      act(() => {
        refused = applyPendingViewDirectives(enterMirrored, directiveTargets(deps))
      })
      expect(runOpenGroupSession).toHaveBeenCalledWith(50n)
      expect(refused).toEqual({ name: 'nested_component_in_context' })
      // Back where it began: the group the walk opened is closed, nothing is
      // selected, and the Scene hears no in-context entry.
      expect(runCloseInnermostSession).toHaveBeenCalledTimes(1)
      expect(window.__hew_test!.getSelection()).toEqual([])
      expect(mockScene.set_ui_context).toHaveBeenLastCalledWith('[]')
    })
  })

  it('a refused entry takes its steps back with Undo, not with a closing step of its own', async () => {
    await withNestedInstance(async () => {
      await renderAndLoad()
      const history = { depth: 5 }
      const priorDepth = mockScene.undo_depth
      const priorCan = mockScene.can_scene_undo
      mockScene.undo_depth = () => history.depth
      mockScene.can_scene_undo = () => history.depth > 0
      try {
        const { runUndo, runCloseInnermostSession } = sessionViewport({ refuseInstances: true, history })
        const { applyPendingViewDirectives, directiveTargets } = await import('./api/liveBridge')
        const deps = liveBridge.deps as Parameters<typeof directiveTargets>[0]
        act(() => {
          applyPendingViewDirectives(enterMirrored, directiveTargets(deps))
        })
        // One step taken (the group's open), one Undo to take it back: the
        // history is the depth it was, and nothing was closed on top of it.
        expect(runUndo).toHaveBeenCalledTimes(1)
        expect(runCloseInnermostSession).not.toHaveBeenCalled()
        expect(history.depth).toBe(5)
        expect(window.__hew_test!.getSelection()).toEqual([])
      } finally {
        mockScene.undo_depth = priorDepth
        mockScene.can_scene_undo = priorCan
      }
    })
  })

  it("the Outliner's entry still walks on past a frame the window declines, as it always did", async () => {
    await withNestedInstance(async () => {
      await renderAndLoad()
      const { runOpenGroupSession, runOpenExplodeSessionOrFallback } = sessionViewport({ refuseGroups: true })
      const deps = liveBridge.deps as { enterNode: (n: { kind: 'instance'; id: bigint }) => unknown }
      let outcome: unknown
      act(() => {
        outcome = deps.enterNode({ kind: 'instance', id: 60n })
      })
      // The group was declined, and the instance step, the fallback entry and
      // the selection still happened: nothing was undone for a person.
      expect(runOpenGroupSession).toHaveBeenCalledWith(50n)
      expect(runOpenExplodeSessionOrFallback).toHaveBeenCalledWith(60n, { kind: 'instance', id: 60n })
      expect(window.__hew_test!.getSelection()).toEqual([{ kind: 'instance', id: '60' }])
      expect(mockScene.set_ui_context).toHaveBeenLastCalledWith('[{"kind":"instance","id":"60"}]')
      // What the bus is told is the first refusal.
      expect(outcome).toEqual({ refused: { name: 'enter_refused', detail: { code: 'ExplodeSessionOpen' } } })
    })
  })

  it('exit_context with one fallback entry pops it and closes no session', async () => {
    await withNestedInstance(async () => {
      await renderAndLoad()
      const { runCloseInnermostSession } = sessionViewport()
      await applyDirectives(enterMirrored)
      runCloseInnermostSession.mockClear()
      await applyDirectives('[{"kind":"exit_context"}]')
      expect(runCloseInnermostSession).not.toHaveBeenCalled()
      expect(mockScene.set_ui_context).toHaveBeenLastCalledWith('[]')
      // The next exit steps out of the group.
      await applyDirectives('[{"kind":"exit_context"}]')
      expect(runCloseInnermostSession).toHaveBeenCalledTimes(1)
    })
  })

  it('exit_context with one session and no fallback closes the innermost session', async () => {
    await renderAndLoad()
    const { runCloseInnermostSession } = sessionViewport()
    act(() => {
      latestViewportProps().onSessionChange?.([{ node: { kind: 'group', id: 50n }, label: 'Group 50' }])
    })
    await applyDirectives('[{"kind":"exit_context"}]')
    expect(runCloseInnermostSession).toHaveBeenCalledTimes(1)
  })

  it('exit_context at the top level does nothing', async () => {
    await renderAndLoad()
    const { runCloseInnermostSession } = sessionViewport()
    await applyDirectives('[{"kind":"exit_context"}]')
    expect(runCloseInnermostSession).not.toHaveBeenCalled()
  })

  it('exit_all_contexts closes every session and clears the fallback', async () => {
    await withNestedInstance(async () => {
      await renderAndLoad()
      const { runCloseInnermostSession } = sessionViewport()
      await applyDirectives(enterMirrored)
      await applyDirectives('[{"kind":"exit_all_contexts"}]')
      expect(runCloseInnermostSession).toHaveBeenCalledTimes(1)
      expect(mockScene.set_ui_context).toHaveBeenLastCalledWith('[]')
    })
  })

  it('exit_all_contexts closes a group and a component session, innermost first', async () => {
    const prior = mockScene.node_parent
    // Instance 61 sits in group 50 too, but is not mirrored here: the
    // viewport opens a session for it (stubbed as a second open frame).
    mockScene.node_parent = vi.fn((kind: number, id: bigint) =>
      kind === 1 && id === 51n ? 50n : undefined,
    )
    try {
      await renderAndLoad()
      const { runOpenGroupSession, runCloseInnermostSession } = sessionViewport()
      await applyDirectives('[{"kind":"enter_context","path":[],"leaf":{"kind":"group","id":"51"}}]')
      expect(runOpenGroupSession.mock.calls).toEqual([[50n], [51n]])
      await applyDirectives('[{"kind":"exit_all_contexts"}]')
      expect(runCloseInnermostSession).toHaveBeenCalledTimes(2)
    } finally {
      mockScene.node_parent = prior
    }
  })

  it('an exit_all right behind an enter, before any render, still closes the session', async () => {
    await withNestedInstance(async () => {
      await renderAndLoad()
      const { runCloseInnermostSession } = sessionViewport()
      await applyDirectivesUnflushed([enterMirrored, '[{"kind":"exit_all_contexts"}]'])
      expect(runCloseInnermostSession).toHaveBeenCalledTimes(1)
      expect(mockScene.set_ui_context).toHaveBeenLastCalledWith('[]')
    })
  })

  it('an exit_context right behind an enter, before any render, pops the fallback entry first and then the session', async () => {
    await withNestedInstance(async () => {
      await renderAndLoad()
      const { runCloseInnermostSession } = sessionViewport()
      await applyDirectivesUnflushed([
        enterMirrored,
        '[{"kind":"exit_context"}]',
        '[{"kind":"exit_context"}]',
      ])
      expect(runCloseInnermostSession).toHaveBeenCalledTimes(1)
    })
  })

  it('an armed gesture leaves the viewport untouched (the Outliner\'s own guard)', async () => {
    await withNestedInstance(async () => {
      await renderAndLoad()
      const { runOpenGroupSession, runOpenExplodeSessionOrFallback, runCloseInnermostSession } = sessionViewport({
        armed: true,
      })
      await applyDirectives(enterMirrored)
      await applyDirectives('[{"kind":"exit_all_contexts"}]')
      expect(runOpenGroupSession).not.toHaveBeenCalled()
      expect(runOpenExplodeSessionOrFallback).not.toHaveBeenCalled()
      expect(runCloseInnermostSession).not.toHaveBeenCalled()
    })
  })

  it('an armed gesture refuses exit and exit_all while a session and a fallback entry are open', async () => {
    await withNestedInstance(async () => {
      await renderAndLoad()
      const { runCloseInnermostSession, setArmed } = sessionViewport()
      await applyDirectives(enterMirrored)
      setArmed(true)
      mockScene.set_ui_context.mockClear()
      await applyDirectives('[{"kind":"exit_context"}]')
      await applyDirectives('[{"kind":"exit_all_contexts"}]')
      expect(runCloseInnermostSession).not.toHaveBeenCalled()
      // The fallback entry is still there.
      expect(mockScene.set_ui_context).not.toHaveBeenCalledWith('[]')
      // Once the gesture ends the same call works.
      setArmed(false)
      await applyDirectives('[{"kind":"exit_all_contexts"}]')
      expect(runCloseInnermostSession).toHaveBeenCalledTimes(1)
    })
  })

  it('the person\'s own context changes reach the Scene mirror too (undo reconcile, double-click)', async () => {
    await renderAndLoad()
    sessionViewport()
    act(() => {
      latestViewportProps().onEnterContext?.({ kind: 'instance', id: 60n })
    })
    expect(mockScene.set_ui_context).toHaveBeenLastCalledWith('[{"kind":"instance","id":"60"}]')
    act(() => {
      ;(latestViewportProps() as { onExitAllContexts?: () => void }).onExitAllContexts?.()
    })
    expect(mockScene.set_ui_context).toHaveBeenLastCalledWith('[]')
  })

  it('a path keeps a fallback instance beneath the leaf', async () => {
    await renderAndLoad()
    sessionViewport()
    await applyDirectives(
      '[{"kind":"enter_context","path":[{"kind":"instance","id":"7"}],"leaf":{"kind":"object","id":"3"}}]',
    )
    expect(mockScene.set_ui_context).toHaveBeenLastCalledWith(
      '[{"kind":"instance","id":"7"},{"kind":"object","id":"3"}]',
    )
  })

  it('a path enters each instance outermost first, then the leaf', async () => {
    await renderAndLoad()
    const { runOpenExplodeSessionOrFallback } = sessionViewport()
    await applyDirectives(
      '[{"kind":"enter_context","path":[{"kind":"instance","id":"7"}],"leaf":{"kind":"object","id":"3"}}]',
    )
    expect(runOpenExplodeSessionOrFallback).toHaveBeenCalledWith(7n, { kind: 'instance', id: 7n })
    expect(window.__hew_test!.getSelection()).toEqual([{ kind: 'object', id: '3' }])
  })
})

describe('App — plugin menus and toolbars', () => {
  const ID = 'com.example.menus'
  const TELL = `plugin:${ID}:tell`
  const MARK = `plugin:${ID}:mark`

  let store: ContributionStore
  let runAction: ReturnType<typeof vi.fn<(plugin: string, action: string, when: unknown) => Promise<'ran'>>>
  let handOver: ((ui: unknown) => void) | null

  const publish = (state: 'enabled' | 'crashed' = 'enabled', present = true): void => {
    store.publish({
      names: new Map([[ID, 'Example Menus']]),
      plugins: !present
        ? []
        : [
            {
              id: ID,
              state,
              blocked: null,
              icons: new Map(),
              manifest: {
                id: ID,
                name: 'Example Menus',
                version: '1.0.0',
                contributes: {
                  actions: [
                    { id: 'mark', label: 'Wombat mark', command: 'mark', when: 'selection.count == 1' },
                    { id: 'tell', label: 'Wombat tell', command: 'tell' },
                  ],
                  menus: { edit: ['tell'], plugin: ['mark', 'tell'], dock: ['tell'], context: ['mark'] },
                  toolbars: [{ id: 'main', label: 'Wombat bar', items: ['mark', 'tell'] }],
                },
              },
            },
          ],
    })
  }

  beforeEach((ctx) => {
    requiresPreview(ctx, 'plugins')
    vi.clearAllMocks()
    localStorage.clear()
    clearRecent()
    setTrayLayout(DEFAULT_TRAY_LAYOUT)
    setShowWelcome(false)
    store = createContributionStore()
    runAction = vi.fn(async (_p: string, _a: string, _w: unknown) => 'ran' as const)
    handOver = null
    pluginSeam.gateOff = false
    pluginSeam.load = async () => (opts: unknown) => {
      const o = opts as { onPluginUi?(ui: unknown): void }
      handOver = (ui) => o.onPluginUi?.(ui as never)
      handOver(createPluginUi({ store, host: { runAction } }))
      return () => handOver?.(null)
    }
  })

  afterEach(() => {
    pluginSeam.load = null
    mockScene.busy = () => false
    mockScene.history_entries_json = () => JSON.stringify({ undo: [], redo: [], savedDepth: null })
    nativeMenu.on = false
    nativeMenu.menuAction = null
  })

  /** Renders the app, waits for the host to start, then publishes. */
  async function started(): Promise<void> {
    await renderAndLoad()
    await waitFor(() => expect(handOver).not.toBeNull())
    act(() => publish())
  }

  const rail = () => within(screen.getByRole('complementary', { name: 'Tool rail' }))
  const railButton = (name: RegExp) => rail().queryByRole('button', { name })
  const dockChip = (id: string) => screen.getByTestId('contextual-dock').querySelector<HTMLButtonElement>(`[data-dock-verb="${id}"]`)
  const openMenu = (name: string) => fireEvent.click(menubar().getByRole('button', { name }))
  const selectObject = () => {
    const calls = vi.mocked(Viewport).mock.calls
    const props = calls[calls.length - 1][0] as unknown as { onSelectMany(nodes: unknown[], mode: string): void }
    act(() => props.onSelectMany([{ kind: 'object', id: 4n }], 'replace'))
  }
  const isOff = (b: HTMLElement) => b.getAttribute('aria-disabled') === 'true' || (b as HTMLButtonElement).disabled

  it('draws a root item and the plugin menu between Tools and Window, and runs one with the window’s own state', async () => {
    await started()
    const names = menubar().getAllByRole('button').map((b) => b.textContent)
    expect(names.indexOf('Example Menus')).toBe(names.indexOf('Tools') + 1)
    openMenu('Edit')
    const row = menubar().getByText('Wombat tell')
    // The plugin's name is on the row.
    expect(row.closest('div')).toHaveTextContent('Example Menus')
    fireEvent.mouseDown(row)
    await waitFor(() => expect(runAction).toHaveBeenCalledTimes(1))
    expect(runAction.mock.calls[0].slice(0, 2)).toEqual([ID, 'tell'])
    expect(runAction.mock.calls[0][2]).toMatchObject({
      selection: { count: 0, kind: 'none' },
      context: { depth: 0, kind: 'root' },
      tool: { active: 'Select' },
      document: { saved: true },
      platform: 'web',
    })
  })

  it('tells the runner when the document has unsaved changes', async () => {
    await started()
    const deps = liveBridge.deps as { reconcile(): void }
    act(() => deps.reconcile())
    fireEvent.click(rail().getByRole('button', { name: /wombat tell/i }))
    await waitFor(() => expect(runAction).toHaveBeenCalled())
    expect(runAction.mock.calls[0][2]).toMatchObject({ document: { saved: false } })
  })

  it('draws the toolbar in the rail and the verbs in the dock, enabled as the selection says', async () => {
    await started()
    expect(rail().getByText('Wombat bar')).toBeInTheDocument()
    expect(isOff(railButton(/wombat mark/i)!)).toBe(true)
    expect(dockChip(MARK)).toBeDisabled()
    fireEvent.click(railButton(/wombat mark/i)!)
    expect(runAction).not.toHaveBeenCalled()

    selectObject()
    await waitFor(() => expect(isOff(railButton(/wombat mark/i)!)).toBe(false))
    expect(dockChip(MARK)).not.toBeDisabled()
    fireEvent.click(railButton(/wombat mark/i)!)
    await waitFor(() => expect(runAction).toHaveBeenCalledTimes(1))
    expect(runAction.mock.calls[0][2]).toMatchObject({ selection: { count: 1, kind: 'object' } })

    fireEvent.click(dockChip(TELL)!)
    await waitFor(() => expect(runAction).toHaveBeenCalledTimes(2))
    expect(runAction.mock.calls[1].slice(0, 2)).toEqual([ID, 'tell'])
  })

  it('lists in the palette only what can run, in a Plugins group, found by the plugin’s name too', async () => {
    await started()
    fireEvent.click(screen.getByRole('button', { name: 'Search tools, actions, help' }))
    const dialog = () => within(screen.getByRole('dialog', { name: 'Command palette' }))
    const search = (q: string) => fireEvent.change(dialog().getByRole('textbox', { name: 'Search' }), { target: { value: q } })
    search('wombat')
    expect(dialog().getByText('Plugins')).toBeInTheDocument()
    expect(dialog().queryByText('Wombat mark')).toBeNull()
    const option = dialog().getByRole('option', { name: /wombat tell/i })
    expect(option).toHaveTextContent('Example Menus')
    search('Example Menus')
    fireEvent.click(dialog().getByText('Wombat tell'))
    await waitFor(() => expect(runAction).toHaveBeenCalledTimes(1))
    expect(runAction.mock.calls[0].slice(0, 2)).toEqual([ID, 'tell'])
  })

  it('shows and hides a toolbar from View ▸ Toolbars, which is absent with none', async () => {
    await renderAndLoad()
    await waitFor(() => expect(handOver).not.toBeNull())
    openMenu('View')
    expect(menubar().queryByText('Toolbars')).toBeNull()
    openMenu('View')
    act(() => publish())
    const entry = () => {
      openMenu('View')
      fireEvent.mouseEnter(menubar().getByText('Toolbars'))
      const label = menubar().getByText('Wombat bar')
      return label.closest('div')!
    }
    let row = entry()
    expect(row.textContent).toContain('✓')
    fireEvent.mouseDown(row)
    await waitFor(() => expect(railButton(/wombat tell/i)).toBeNull())
    expect(rail().queryByText('Wombat bar')).toBeNull()
    row = entry()
    expect(row.textContent).not.toContain('✓')
    fireEvent.mouseDown(row)
    await waitFor(() => expect(railButton(/wombat tell/i)).not.toBeNull())
  })

  it('follows the store: a crash greys the items and names the state, and removal takes them away', async () => {
    await started()
    selectObject()
    act(() => publish('crashed'))
    const button = railButton(/wombat tell/i)!
    expect(isOff(button)).toBe(true)
    expect(button.getAttribute('title')).toMatch(/stopped/i)
    expect(dockChip(TELL)).toBeDisabled()
    act(() => publish('enabled', false))
    expect(railButton(/wombat/i)).toBeNull()
    expect(menubar().queryByRole('button', { name: 'Example Menus' })).toBeNull()
    expect(dockChip(TELL)).toBeNull()
  })

  it('takes everything away when the host hands back its UI', async () => {
    await started()
    act(() => handOver!(null))
    expect(railButton(/wombat/i)).toBeNull()
    expect(menubar().queryByRole('button', { name: 'Example Menus' })).toBeNull()
  })

  it('draws nothing while the plugin-contributions behavior is off', async () => {
    pluginSeam.gateOff = true
    await started()
    expect(railButton(/wombat/i)).toBeNull()
    expect(menubar().queryByRole('button', { name: 'Example Menus' })).toBeNull()
    expect(dockChip(TELL)).toBeNull()
    openMenu('Edit')
    expect(menubar().queryByText('Wombat tell')).toBeNull()
  })

  it('drops a click while a plugin command holds the document, like any menu command', async () => {
    await started()
    mockScene.busy = () => true
    fireEvent.click(railButton(/wombat tell/i)!)
    openMenu('Edit')
    fireEvent.mouseDown(menubar().getByText('Wombat tell'))
    await act(async () => {})
    expect(runAction).not.toHaveBeenCalled()
  })

  it('runs an item chosen in a native menu', async () => {
    nativeMenu.on = true
    await started()
    await waitFor(() => expect(nativeMenu.menuAction).not.toBeNull())
    act(() => nativeMenu.menuAction!({ payload: TELL }))
    await waitFor(() => expect(runAction).toHaveBeenCalledTimes(1))
    expect(runAction.mock.calls[0].slice(0, 2)).toEqual([ID, 'tell'])
    expect(runAction.mock.calls[0][2]).toMatchObject({ platform: 'desktop' })
  })

  describe('and the native macOS menu', () => {
    // As in the Smooth check mark block: under load a dynamic import of
    // `invoke` can resolve to the real module, which goes through this.
    beforeEach(() => {
      ;(window as unknown as Record<string, unknown>).__TAURI_INTERNALS__ = {
        invoke: (cmd: string, args?: unknown) => nativeMenu.invoke(cmd, args),
      }
    })
    afterEach(() => {
      delete (window as unknown as Record<string, unknown>).__TAURI_INTERNALS__
      tauriMode.on = false
    })

    interface Spec {
      pluginMenus: { items: { id?: string; enabled?: boolean }[] }[]
      toolbars: { shown: boolean }[]
    }
    const pushes = (spy: { mock: { calls: unknown[][] } } = nativeMenu.invoke): Spec[] =>
      spy.mock.calls.filter((c) => c[0] === 'plugin_set_menus').map((c) => (c[1] as { spec: Spec }).spec)
    const last = (): Spec | undefined => pushes()[pushes().length - 1]
    const markEnabled = () => last()?.pluginMenus[0]?.items.find((i) => i.id === MARK)?.enabled
    const settled = () => act(async () => { await vi.dynamicImportSettled() })

    it('pushes the contributions on macOS desktop, and again when the selection changes', async () => {
      nativeMenu.on = true
      await started()
      await waitFor(() => expect(markEnabled()).toBe(false))
      selectObject()
      await waitFor(() => expect(markEnabled()).toBe(true))
    })

    it('pushes again when the window gains focus, and not when it loses it', async () => {
      nativeMenu.on = true
      // The window's focus events. Spied on the real class: the app's mount
      // makes several imports of the window module at once, and a module
      // mock does not reach all of them.
      const { Window } = await vi.importActual<typeof import('@tauri-apps/api/window')>('@tauri-apps/api/window')
      const listeners: ((event: { payload: boolean }) => void)[] = []
      const spy = vi.spyOn(Window.prototype, 'onFocusChanged').mockImplementation(async (cb) => {
        listeners.push(cb as (event: { payload: boolean }) => void)
        return () => {}
      })
      const internals = (window as unknown as { __TAURI_INTERNALS__: Record<string, unknown> }).__TAURI_INTERNALS__
      internals.metadata = { currentWindow: { label: 'main' }, currentWebview: { windowLabel: 'main', label: 'main' } }
      internals.transformCallback = () => 0
      internals.unregisterCallback = () => {}
      const globals = window as unknown as Record<string, unknown>
      globals.__TAURI_EVENT_PLUGIN_INTERNALS__ = { unregisterListener: () => {} }
      onTestFinished(() => {
        spy.mockRestore()
        delete globals.__TAURI_EVENT_PLUGIN_INTERNALS__
      })
      await started()
      await waitFor(() => expect(markEnabled()).toBe(false))
      await waitFor(() => expect(listeners.length).toBeGreaterThan(0))
      await settled()
      const before = pushes().length
      const focus = (payload: boolean) => act(async () => { for (const cb of listeners) cb({ payload }) })
      await focus(false)
      await settled()
      expect(pushes()).toHaveLength(before)
      await focus(true)
      await waitFor(() => expect(pushes()).toHaveLength(before + 1))
      // Unmounted while the stand-in bridge is still there to unlisten from.
      cleanup()
      await settled()
    })

    it('shows and hides a toolbar from its native check item, a plugin command running or not', async () => {
      nativeMenu.on = true
      await started()
      await waitFor(() => expect(nativeMenu.menuAction).not.toBeNull())
      await waitFor(() => expect(last()?.toolbars[0]?.shown).toBe(true))
      const choose = () => act(() => nativeMenu.menuAction!({ payload: `plugin-toolbar:${ID}:main` }))
      choose()
      await waitFor(() => expect(last()?.toolbars[0]?.shown).toBe(false))
      expect(railButton(/wombat tell/i)).toBeNull()
      mockScene.busy = () => true
      choose()
      await waitFor(() => expect(last()?.toolbars[0]?.shown).toBe(true))
      expect(railButton(/wombat tell/i)).not.toBeNull()
      expect(runAction).not.toHaveBeenCalled()
    })

    it('clears the window’s items when the host hands back its UI, and pushes no more', async () => {
      nativeMenu.on = true
      await started()
      await waitFor(() => expect(markEnabled()).toBe(false))
      act(() => handOver!(null))
      await waitFor(() => expect(last()?.pluginMenus).toEqual([]))
      await settled()
      const count = pushes().length
      selectObject()
      await settled()
      expect(pushes()).toHaveLength(count)
    })

    it('pushes nothing while the plugin-contributions behavior is off', async () => {
      nativeMenu.on = true
      pluginSeam.gateOff = true
      await started()
      selectObject()
      await settled()
      expect(pushes()).toEqual([])
    })

    it.each([
      ['the web', false],
      ['a desktop that is not a Mac', true],
    ])('pushes nothing on %s', async (_name, desktop) => {
      tauriMode.on = desktop
      await started()
      selectObject()
      await settled()
      expect(pushes(tauriCore.invoke)).toEqual([])
      expect(pushes()).toEqual([])
    })
  })

  it('badges a plugin’s history entry with its name', async () => {
    mockScene.history_entries_json = () =>
      JSON.stringify({
        undo: [{ label: 'Wombat edit', origin: { connection: `plugin:${ID}` }, bookkeeping: false }],
        redo: [],
        savedDepth: null,
      })
    await started()
    fireEvent.click(screen.getByRole('button', { name: /^changes$/i }))
    const entry = await screen.findByText('Wombat edit')
    const badge = within(entry.parentElement!).getByText('Example Menus')
    expect(badge.getAttribute('title')).toContain(ID)
    expect(within(entry.parentElement!).queryByText('API')).toBeNull()
  })
})

describe('App — the plugin host’s windows and toasts', () => {
  const ID = 'com.example.windows'
  type Options = {
    toast(message: string, look?: { isError: boolean; actions?: { label: string; run(): void }[] }): void
    onPluginWindows?(windows: unknown): void
  }
  let options: Options | null

  beforeEach((ctx) => {
    requiresPreview(ctx, 'plugins')
    vi.clearAllMocks()
    localStorage.clear()
    setTrayLayout(DEFAULT_TRAY_LAYOUT)
    setShowWelcome(false)
    options = null
    pluginSeam.gateOff = false
    pluginSeam.load = async () => (opts: unknown) => {
      options = opts as Options
      return () => {}
    }
  })
  afterEach(() => {
    pluginSeam.load = null
  })

  async function started(): Promise<Options> {
    await renderAndLoad()
    await waitFor(() => expect(options).not.toBeNull())
    return options!
  }

  it('mounts the window layer over the viewport, gives the host each frame’s element, and reports close and Reload', async () => {
    const host = await started()
    const closeWindow = vi.fn()
    const restartPlugin = vi.fn(() => new Promise<void>(() => {}))
    const frames: HTMLElement[] = []
    const store = createWindowStore({
      contributions: createContributionStore(),
      readFile: async () => new ArrayBuffer(0),
      closeWindow,
      restartPlugin,
      createFrame: async (node) => {
        frames.push(node)
        return { port: {} as never, focused: () => false, blur: () => {}, remove: () => {} }
      },
      log: () => {},
    })
    act(() => host.onPluginWindows!(store.windows))
    // Nothing is drawn, and nothing loaded, while no window is open.
    expect(document.querySelector('[data-plugin-window]')).toBeNull()

    const elsewhere = document.createElement('input')
    document.body.appendChild(elsewhere)
    elsewhere.focus()
    const row = { plugin: ID, window: 'main', pluginName: 'Wombat List', title: 'Parts', state: 'starting' as const, blocked: null }
    let opened!: Promise<unknown>
    act(() => {
      store.layer.show([row])
      opened = store.openSurface({ plugin: ID, window: 'main', title: 'Parts' }, () => {})
    })
    await waitFor(() => expect(frames).toHaveLength(1))
    await opened
    const dialog = screen.getByRole('dialog', { name: /Wombat List/ })
    expect(frames).toHaveLength(1)
    expect(dialog.contains(frames[0])).toBe(true)
    // The layer sits directly in the positioned box the viewport is in.
    expect(dialog.parentElement!.style.position).toBe('relative')
    // A window the person did not ask for takes no keys.
    expect(document.activeElement).toBe(elsewhere)
    act(() => store.layer.focus(ID, 'main'))
    expect(document.activeElement).toBe(elsewhere)

    act(() => store.layer.show([{ ...row, state: 'stopped' }]))
    fireEvent.click(within(dialog).getByRole('button', { name: 'Reload' }))
    expect(restartPlugin).toHaveBeenCalledExactlyOnceWith(ID)
    expect(within(dialog).getByRole('button', { name: 'Reload' })).toBeDisabled()
    fireEvent.click(within(dialog).getByRole('button', { name: 'Close' }))
    expect(closeWindow).toHaveBeenCalledExactlyOnceWith(ID, 'main')

    act(() => host.onPluginWindows!(null))
    expect(document.querySelector('[data-plugin-window]')).toBeNull()
    elsewhere.remove()
  })

  it('a plugin’s toast carries the plugin’s name, and its words are not read as Hew’s', async () => {
    const host = await started()
    act(() => host.toast(...hostToast('kernel panic: unreachable', { from: 'Wombat List', kind: 'info' })))
    const toast = screen.getByTestId('toast')
    expect(toast).toHaveTextContent('Wombat List: kernel panic: unreachable')
    // No crash banner.
    expect(screen.queryByText(/A kernel error occurred/)).toBeNull()
    expect(within(toast).queryByRole('button')).toBeNull()
  })

  it('the stopped plugin’s toast has Reload, which runs once', async () => {
    const host = await started()
    const run = vi.fn()
    act(() => host.toast(...hostToast('Wombat List stopped working.', { kind: 'error', action: { label: 'Reload', run } })))
    fireEvent.click(within(screen.getByTestId('toast')).getByRole('button', { name: 'Reload' }))
    expect(run).toHaveBeenCalledTimes(1)
    expect(screen.queryByTestId('toast')).toBeNull()
  })
})

// ---------------------------------------------------------------------------
// open-plugins (docs/design/plugins/LIBRARY-PLUGINS-SIDE.md D10 to D14)
// ---------------------------------------------------------------------------

describe('App — open-plugins', () => {
  const on = () => {
    pluginSeam.load = async () => () => () => {}
    pluginSeam.side = {
      label: 'Plugins',
      searchPlaceholder: 'Search plugins…',
      Side: () => <div data-testid="plugins-side-stub" />,
    }
  }
  const libraryDialog = () => screen.queryByRole('dialog', { name: 'Library' })
  const sideStub = () => screen.queryByTestId('plugins-side-stub')
  const openPalette = () => {
    fireEvent.click(screen.getByRole('button', { name: 'Search tools, actions, help' }))
    const dialog = within(screen.getByRole('dialog', { name: 'Command palette' }))
    fireEvent.change(dialog.getByRole('textbox', { name: 'Search' }), { target: { value: 'Plugins' } })
    return dialog
  }
  const fromPalette = () => fireEvent.click(openPalette().getByRole('option', { name: /^Plugins/ }))
  const openWindowMenu = () => fireEvent.click(menubar().getByRole('button', { name: 'Window' }))
  const fromMenu = (label: string) => {
    openWindowMenu()
    fireEvent.mouseDown(menubar().getByText(label))
  }
  const libraryWindowCalls = () => tauriCore.invoke.mock.calls.filter(([cmd]) => cmd === 'open_library_window')

  beforeEach(() => {
    vi.clearAllMocks()
    localStorage.clear()
    clearRecent()
    setTrayLayout(DEFAULT_TRAY_LAYOUT)
    setShowWelcome(false)
  })
  afterEach(() => {
    pluginSeam.load = null
    pluginSeam.side = null
    tauriMode.on = false
  })

  it('is in neither the palette nor the Window menu while the feature is off', async () => {
    await renderAndLoad()
    expect(openPalette().queryByRole('option', { name: /^Plugins/ })).toBeNull()
    fireEvent.keyDown(screen.getByRole('textbox', { name: 'Search' }), { key: 'Escape' })
    openWindowMenu()
    expect(menubar().queryByText('Plugins')).toBeNull()
  })

  it('from the palette opens the Library dialog on Plugins', async (ctx) => {
    requiresPreview(ctx, 'plugins')
    on()
    await renderAndLoad()
    fromPalette()
    expect(libraryDialog()).toBeInTheDocument()
    expect(await screen.findByTestId('plugins-side-stub')).toBeInTheDocument()
  })

  it('switches an open dialog to Plugins and never closes it', async (ctx) => {
    requiresPreview(ctx, 'plugins')
    on()
    await renderAndLoad()
    fromMenu('Library')
    expect(libraryDialog()).toBeInTheDocument()
    expect(sideStub()).toBeNull()
    fromMenu('Plugins')
    expect(await screen.findByTestId('plugins-side-stub')).toBeInTheDocument()
    fromMenu('Plugins')
    expect(libraryDialog()).toBeInTheDocument()
    expect(sideStub()).toBeInTheDocument()
  })

  it('a dialog closed on Plugins reopens on Library, and on Plugins when asked again', async (ctx) => {
    requiresPreview(ctx, 'plugins')
    on()
    await renderAndLoad()
    fromMenu('Plugins')
    await screen.findByTestId('plugins-side-stub')
    fromMenu('Library')
    expect(libraryDialog()).toBeNull()
    fromMenu('Library')
    expect(libraryDialog()).toBeInTheDocument()
    expect(sideStub()).toBeNull()
    fromMenu('Library')
    fromMenu('Plugins')
    expect(await screen.findByTestId('plugins-side-stub')).toBeInTheDocument()
  })

  it('on desktop asks the shell for the Plugins side; open-library names no side', async (ctx) => {
    requiresPreview(ctx, 'plugins')
    on()
    tauriMode.on = true
    await renderAndLoad()
    fromPalette()
    await waitFor(() => expect(libraryWindowCalls()).toHaveLength(1))
    expect(libraryWindowCalls()[0][1]).toEqual({ side: 'plugins' })
    expect(libraryDialog()).toBeNull()

    fireEvent.click(screen.getByRole('button', { name: 'Search tools, actions, help' }))
    const palette = within(screen.getByRole('dialog', { name: 'Command palette' }))
    fireEvent.change(palette.getByRole('textbox', { name: 'Search' }), { target: { value: 'Library' } })
    fireEvent.click(palette.getByRole('option', { name: /^Library\s*Browse/ }))
    await waitFor(() => expect(libraryWindowCalls()).toHaveLength(2))
    expect((libraryWindowCalls()[1][1] as { side?: string } | undefined)?.side).toBeUndefined()
  })
})

// docs/design/lost-actions.md D32 and D37 (b): App tells the viewport the
// document changed, and its measurement callback forwards a blocked value.
describe('App — the measurement box and the viewport are told', () => {
  function viewportProps(): {
    onMeasurement: (text: string, opts?: { frozen?: boolean; blocked?: { code: string; reason: string } }) => void
    onDocumentChanged: () => void
    apiRef?: { current: Record<string, unknown> | null }
  } {
    const calls = vi.mocked(Viewport).mock.calls
    return calls[calls.length - 1][0] as never
  }

  it('a blocked value shows with its reason; the next plain reading clears it', async () => {
    await renderAndLoad()
    const reason = 'Push/Pull already finished. Click to start again.'
    act(() => viewportProps().onMeasurement('50', { blocked: { code: 'RetypeEnded', reason } }))
    expect(screen.getByText(reason)).toBeInTheDocument()
    expect(document.querySelector('[aria-invalid="true"]')?.textContent).toContain('50')
    expect(document.querySelector('.hew-vcb-caret')).not.toBeNull()
    act(() => viewportProps().onMeasurement('51'))
    expect(screen.queryByText(reason)).toBeNull()
    expect(document.querySelector('[aria-invalid="true"]')).toBeNull()
  })

  it('a frozen reading still hides the caret', async () => {
    await renderAndLoad()
    act(() => viewportProps().onMeasurement('1m', { frozen: true }))
    expect(screen.getByText('1m')).toBeInTheDocument()
    expect(document.querySelector('.hew-vcb-caret')).toBeNull()
  })

  it('a document change reaches viewportApi.documentChanged', async () => {
    await renderAndLoad()
    const documentChanged = vi.fn()
    const ref = viewportProps().apiRef
    act(() => {
      if (ref !== undefined) ref.current = { documentChanged, sessionStack: () => [], sessionMembers: () => null }
    })
    act(() => viewportProps().onDocumentChanged())
    expect(documentChanged).toHaveBeenCalled()
  })
})

// ---------------------------------------------------------------------------
// Library insert of an item the kernel will not open (D41): the Insert toast
// carries the designed copy for a typed load failure, never the raw
// `CODE: message` the wasm boundary threw.
// ---------------------------------------------------------------------------

describe('App — Library insert of an item the kernel will not open (D41)', () => {
  const TOO_MANY = "This file's nested components repeat past a million parts, which is more than Hew can open."
  const TOO_DEEP = 'This file nests components more than 64 levels deep, which is more than Hew can open.'

  it.each([
    ['TooManyPlacements', 'TooManyPlacements: the document expands beyond 1000000 placements', TOO_MANY],
    ['NestingTooDeep', 'NestingTooDeep: nesting exceeds 64 levels', TOO_DEEP],
  ])('%s: the Insert toast carries the designed text and no raw code', async (_code, raw, designed) => {
    ghostFailure.message = raw
    tauriMode.on = true
    onTestFinished(() => {
      ghostFailure.message = ''
      tauriMode.on = false
      libraryStandIn.store = null
      itemSummary.value = null
    })
    const none = async () => []
    libraryStandIn.store = {
      available: () => true,
      list: async () => [{ fileName: 'Component 1.hew', size: 4, mtimeMs: 0 }],
      write: async () => {},
      read: async () => new Uint8Array([1, 2, 3, 4]),
      nameForPath: async () => null,
      folderInfo: async () => ({ path: null, kind: 'folder' }),
      readThumbnail: async () => null,
      writeThumbnail: async () => {},
      readSources: async () => null,
      readSourceCache: async () => null,
      editingNames: none,
      capabilities: () => ({ canReveal: false, canChooseFolder: false, canDownload: false }),
      subscribe: () => () => {},
      subscribeSources: () => () => {},
    }
    itemSummary.value = {
      format_version: 1, objects: 0, materials: 0, components: 1, instances: 1, groups: 0,
      world_sketches: 0, annotations: 0, guides: 0, first_component_name: 'Component 1',
      first_root_name: null, doc_attrs: {},
    }
    await renderAndLoad()
    fireEvent.keyDown(document, { key: 'k', ctrlKey: true })
    await screen.findByRole('dialog', { name: /command palette/i })
    fireEvent.change(screen.getByRole('textbox', { name: /search/i }), { target: { value: 'Component 1' } })
    const entry = await screen.findByText(/Insert .*Component 1/)
    fireEvent.click(entry)
    // The reason may sit inside a "Couldn't preview ..." lead-in; the designed text must be in the toast.
    await waitFor(() => expect(document.body.textContent ?? '').toContain(designed))
    expect(document.body.textContent ?? '').not.toContain(raw)
  })
})
