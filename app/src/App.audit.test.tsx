/**
 * Audit tests: entering a container from the Outliner, and the dimension text
 * editor while the document is held. Each test fails on the code as it
 * stands. The mocks are App.test.tsx's own.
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
  // The loading state says "Loading kernel…". Wait for it to clear.
  await waitFor(() => screen.getByTitle('Rectangle (R)'), { timeout: 2000 })
}

// ---------------------------------------------------------------------------
// Tests
// ---------------------------------------------------------------------------

type ViewportProps = {
  apiRef: { current: Record<string, unknown> | null }
  onSessionChange: (frames: { node: { kind: string; id: bigint }; label: string }[]) => void
  onOpenAnnotationEditor: (info: { id: bigint; screenX: number; screenY: number; initialText: string; placeholder: string }) => void
}
const viewportProps = (): ViewportProps => {
  const calls = vi.mocked(Viewport).mock.calls
  return calls[calls.length - 1][0] as never
}

describe('App — Delete right after entering a group from the Outliner', () => {
  // A3
  // Skipped: A3 held, an existing test asserts the container stays selected.
  it.fails('does not send the opened group itself to Delete', async () => {
    vi.clearAllMocks()
    Element.prototype.scrollIntoView = vi.fn()
    const priorTopLevel = mockScene.top_level_nodes
    const priorGroups = mockScene.group_ids
    const priorName = mockScene.group_name
    const priorBusy = mockScene.busy
    Object.assign(mockScene, { node_is_live: () => true })
    mockScene.top_level_nodes = () => [{ kind: 'group', id: 50n }]
    mockScene.group_ids = () => new BigUint64Array([50n])
    mockScene.group_name = () => 'Shed'
    try {
      await renderAndLoad()
      const { apiRef, onSessionChange } = viewportProps()
      let open: { kind: string; id: bigint }[] = []
      const runDelete = vi.fn()
      act(() => {
        apiRef.current = {
          sessionStack: () => open,
          sessionMembers: () => null,
          hasArmedGesture: () => false,
          runDelete,
          // The kernel hides the group for as long as it is open.
          runOpenGroupSession: (id: bigint) => {
            open = [{ kind: 'group', id }]
            mockScene.top_level_nodes = () => [{ kind: 'object', id: 7n }]
            mockScene.group_ids = () => new BigUint64Array()
            onSessionChange([{ node: { kind: 'group', id }, label: 'Shed' }])
            return { ok: true }
          },
          runCloseInnermostSession: vi.fn(() => true),
        }
      })
      const row = await waitFor(() => screen.getByText('Shed'))
      act(() => { fireEvent.doubleClick(row) })
      expect(open, 'the Outliner opened the group').toHaveLength(1)
      act(() => { fireEvent.keyDown(window, { key: 'Delete' }) })
      const sent = runDelete.mock.calls.flatMap((c) => c[0] as { kind: string; id: bigint }[])
      expect(sent).not.toContainEqual({ kind: 'group', id: 50n })
    } finally {
      mockScene.top_level_nodes = priorTopLevel
      mockScene.group_ids = priorGroups
      mockScene.group_name = priorName
      mockScene.busy = priorBusy
    }
  })
})

describe('App — the dimension text editor while the document is held', () => {
  // A9
  it('still commits the typed text once the hold is over', async () => {
    vi.clearAllMocks()
    const priorBusy = mockScene.busy
    let held = false
    mockScene.busy = () => held
    try {
      await renderAndLoad()
      const { apiRef, onOpenAnnotationEditor } = viewportProps()
      const commit = vi.fn()
      act(() => {
        apiRef.current = { commitAnnotationEditorText: commit, cancelAnnotationEditor: vi.fn() }
        onOpenAnnotationEditor({ id: 1n, screenX: 10, screenY: 10, initialText: 'A', placeholder: '' })
      })
      const field = screen.getByTestId('annotation-editor')
      fireEvent.change(field, { target: { value: 'typed' } })
      held = true
      act(() => { fireEvent.keyDown(field, { key: 'Enter' }) })
      expect(commit, 'nothing is written while held').not.toHaveBeenCalled()
      held = false
      const still = screen.getByTestId('annotation-editor')
      act(() => { fireEvent.keyDown(still, { key: 'Enter' }) })
      expect(commit).toHaveBeenCalledWith('typed')
    } finally {
      mockScene.busy = priorBusy
    }
  })
})
