/**
 * App, desktop: a `.hewplugin` handed to a model window (D26) by a drop, the
 * command line or a second launch. It is never staged or read; a notice
 * says where plugins are installed from and offers to open that place.
 *
 * The page classifies dropped paths itself. For the command line and a
 * second launch the shell sends no path: the event `plugin-package-opened`
 * to a running window, and the command `take_pending_package_notice`
 * (answering true once) for a window that was not listening yet.
 * (Mock setup copied from App.dropUnsupportedTauri.test.tsx.)
 */

import { render, screen, fireEvent, waitFor, within, act } from '@testing-library/react'
import { describe, expect, it, vi, beforeEach } from 'vitest'

vi.hoisted(() => {
  // The harness can hand a concurrent first-time dynamic import of
  // `@tauri-apps/api/core` the real package instead of the mock below (see
  // the note above makeNonPristine). The real `invoke` forwards to this
  // object, so route it to the same mock: a call is then recorded whichever
  // module the import resolved to. The real `invoke` defaults a missing
  // argument object to `{}`; drop it again so recorded calls match.
  const internals = {
    invoke: (cmd: string, args?: Record<string, unknown>) =>
      args !== undefined && Object.keys(args).length > 0
        ? (invokeMock as unknown as (c: string, a: unknown) => Promise<unknown>)(cmd, args)
        : invokeMock(cmd),
  }
  Object.defineProperty(window, '__TAURI_INTERNALS__', { value: internals, configurable: true })
})

// The Plugins switch is stored before anything loads.
const seam = vi.hoisted(() => {
  localStorage.setItem('hew.settings.preview', JSON.stringify({ off: [], on: ['plugins'] }))
  return { off: false, staged: [] as string[] }
})

const menubar = () => within(screen.getByTestId('menu-bar'))

// ---------------------------------------------------------------------------
// Mocks — vi.mock() is hoisted before imports, so these must appear first.
// ---------------------------------------------------------------------------

const mockScene = {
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
  // (The full health_report_json is the panel's, read only while it is expanded.)
  health_summary_json: () =>
    '{"counts":{"objects":0,"solids":0,"flat_sheets":0,"bent_sheets":0,"cappable":0,"holes":0,"mixed":0,"non_manifold":0},"open":[]}',
  // No running command holds the document (the real Scene always has busy()).
  busy: () => false,
  can_scene_undo: () => false,
  can_scene_redo: () => false,
  // Lane C (docs/design/v1.1-cycle.md): this mock is not a real, stateful
  // kernel document, so `at_saved_mark` statically mirrors the OLD
  // unconditional "any mutation dirties" behavior every test here already
  // assumes — `handleDocumentChanged` only reads it after a real mutation
  // fired (never on mount), so `false` here reproduces the pre-Lane-C
  // `afterMutation` latch exactly. No test in this file exercises Save, so
  // `mark_saved`/`undo_depth` are unexercised no-op stubs.
  at_saved_mark: () => false,
  mark_saved: vi.fn(),
  undo_depth: () => 0,
  redo_depth: () => 0,
  history_entries_json: () => JSON.stringify({ undo: [], redo: [], savedDepth: null }),
  geo_reference_json: () => 'null',
  save: () => new Uint8Array(),
  load: vi.fn(),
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
  object_mesh: () => ({ positions: () => new Float32Array(), free: () => {} }),
  instance_pose: () => undefined as Float64Array | undefined,
  node_leaf_objects: () => new BigUint64Array(),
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

vi.mock('./viewport/Viewport', () => ({
  default: vi.fn(() => <div data-testid="viewport-stub" />),
}))

const openAnyMock = vi.fn()
const openForImportMock = vi.fn()
const writeToMock = vi.fn()
const fileSaveMock = vi.fn()
vi.mock('./io/fileHost', async (importOriginal) => {
  const actual = await importOriginal<typeof import('./io/fileHost')>()
  return {
    ...actual,
    makeFileHost: () => ({
      open: vi.fn(),
      save: fileSaveMock,
      saveAs: vi.fn(),
      openForImport: openForImportMock,
      openAny: openAnyMock,
      exportBinary: vi.fn(),
      writeTo: writeToMock,
    }),
  }
})

const recoveryClaimMock = vi.fn(async (_slot: string): Promise<unknown> => null)
vi.mock('./io/recoveryStore', async (importOriginal) => {
  const actual = await importOriginal<typeof import('./io/recoveryStore')>()
  return {
    ...actual,
    makeRecoveryStore: () => ({
      write: async () => {},
      list: async () => [],
      claim: (slot: string) => recoveryClaimMock(slot),
      clear: async () => {},
      discardAll: async () => {},
    }),
  }
})

// The Library store: no folder and no items unless a test sets nameForPath.
const libStoreMock = {
  available: () => true,
  folderInfo: async () => ({ path: null }),
  chooseFolder: async () => null,
  list: vi.fn(async (): Promise<unknown[]> => []),
  read: vi.fn(async (_n: string) => new Uint8Array([1])),
  write: vi.fn(async (_n: string, _b: Uint8Array) => {}),
  remove: async () => {},
  readThumbnail: async () => null,
  writeThumbnail: async () => {},
  reveal: async () => {},
  itemPath: async () => null,
  nameForPath: vi.fn(async (_p: string): Promise<string | null> => null),
  capabilities: () => ({ canReveal: true, canChooseFolder: true, canDownload: false }),
  subscribe: () => () => {},
}
vi.mock('./io/libraryStore', async (importOriginal) => {
  const actual = await importOriginal<typeof import('./io/libraryStore')>()
  return { ...actual, libraryStore: () => libStoreMock }
})
const readItemSummaryMock = vi.fn(async (_b: Uint8Array): Promise<unknown> => ({ doc_attrs: {} }))
vi.mock('./library/itemFiles', async (importOriginal) => {
  const actual = await importOriginal<typeof import('./library/itemFiles')>()
  return {
    ...actual,
    readItemSummary: (b: Uint8Array) => readItemSummaryMock(b),
    renderItemThumbnail: async () => null,
  }
})

// Every Tauri surface App.tsx touches, stubbed permissively: unsubscribe
// functions for every listener, and a single invoke mock that resolves a
// sensible default per command (null/[] for queries, undefined for
// fire-and-forget) unless a test overrides it — most of App's Tauri-gated
// effects (title push, menu sync, startup handoff, window-list fetch) fire
// on every render regardless of what a given test cares about, and must not
// throw or hang the test.
const invokeMock = vi.fn(async (cmd: string): Promise<unknown> => {
  switch (cmd) {
    case 'get_recents':
    case 'list_windows':
      return []
    case 'take_pending_recovery':
    case 'take_pending_window_open':
    case 'take_pending_open':
    case 'updater_available':
      return null
    case 'read_file':
      // openPath's `.hew` branch reads this and feeds it straight to
      // mockScene.load (a no-op mock — content is irrelevant to the tests
      // below, only that the read succeeds).
      return new ArrayBuffer(0)
    default:
      return undefined
  }
})
vi.mock('@tauri-apps/api/core', () => ({ invoke: invokeMock }))
vi.mock('@tauri-apps/api/event', () => ({ listen: vi.fn(async () => () => {}) }))
// Needed so App.tsx's menu-action/menu-open-path listener-registration
// effects resolve cleanly at mount instead of throwing against the real,
// un-Tauri'd package (see the coverage note further down on why these two
// listeners aren't asserted on directly here).
const webviewListenMock = vi.fn(async (_event: string, _handler: (e: { payload: string }) => void) =>
  () => {},
)
vi.mock('@tauri-apps/api/webviewWindow', () => ({
  getCurrentWebviewWindow: () => ({ listen: webviewListenMock }),
}))
// A single stable mock (not a fresh vi.fn() per getCurrentWebview() call) so
// tests can grab the registered drag-drop handler and invoke it directly to
// simulate a real OS file drop.
const dragDropMock = vi.fn(
  async (_handler: (e: { payload: { type: string; paths?: string[]; position?: { x: number; y: number } } }) => void) => () => {},
)
vi.mock('@tauri-apps/api/webview', () => ({
  getCurrentWebview: () => ({ onDragDropEvent: dragDropMock }),
}))
// Stable so the close-guard tests can grab the registered close handler and
// see whether the window was destroyed.
type CloseHandler = (event: { preventDefault: () => void }) => Promise<void>
const closeRequestedMock = vi.fn(async (_handler: CloseHandler) => () => {})
const destroyMock = vi.fn(async () => {})
vi.mock('@tauri-apps/api/window', () => ({
  getCurrentWindow: () => ({
    label: 'main',
    setTitle: vi.fn(async () => {}),
    close: vi.fn(async () => {}),
    destroy: destroyMock,
    onFocusChanged: vi.fn(async () => () => {}),
    onCloseRequested: closeRequestedMock,
  }),
  getAllWindows: vi.fn(async () => []),
}))
// Stable reference so tests can assert the discard prompt was (or, for the
// new-window route, was NOT) shown — "nothing is discarded when a new window
// opens" is the whole point of routing through open_in_new_window instead of
// a guarded replace.
const askMock = vi.fn(async () => true)
vi.mock('@tauri-apps/plugin-dialog', () => ({ ask: askMock }))

// Stand-ins for what is behind the doors: the host does nothing, the
// Library's Plugins side is a marker, and the installer records any call
// that would stage a package.
vi.mock('./preview/loaderRoots', async (importOriginal) => {
  const actual = await importOriginal<typeof import('./preview/loaderRoots')>()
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
vi.mock('./preview', async (importOriginal) => {
  const actual = await importOriginal<typeof import('./preview')>()
  return { ...actual, loaderEnabled: (id: string) => (id === 'plugins' && seam.off ? false : actual.loaderEnabled(id)) }
})
vi.mock('./plugins/installer', async (importOriginal) => {
  const actual = await importOriginal<typeof import('./plugins/installer')>()
  const inst = new Proxy(
    {},
    {
      get: (_t, key) => {
        if (typeof key !== 'string' || key === 'then') return undefined
        if (/^on|subscribe/i.test(key)) return () => () => {}
        return (..._args: unknown[]) => {
          if (/stage|pick|install|commit/i.test(key)) seam.staged.push(key)
          return Promise.resolve(undefined)
        }
      },
    },
  )
  return { ...actual, pluginInstaller: () => inst }
})

import App from './App'
import { requiresPreview } from './test/requiresPreview'
import * as LogStore from './log/LogStore'
import { UnsupportedFileError } from './io/fileHost'
import { setShowWelcome } from './settings/welcomeScreen'

beforeEach(() => {
  vi.clearAllMocks()
  setShowWelcome(false)
  invokeMock.mockImplementation(async (cmd: string) => {
    switch (cmd) {
      case 'get_recents':
      case 'list_windows':
        return []
      case 'take_pending_recovery':
      case 'take_pending_window_open':
      case 'take_pending_open':
      case 'updater_available':
        return null
      default:
        return undefined
    }
  })
})

async function renderAndLoad() {
  render(<App />)
  await waitFor(() => screen.getByTitle('Rectangle (R)'), { timeout: 2000 })
}


const NOTICE = 'Plugins are installed from the Library.'
const UNSUPPORTED = 'Hew cannot open this kind of file.'
type DragHandler = (e: { payload: { type: string; paths?: string[]; position?: { x: number; y: number } } }) => void

async function dragHandler(): Promise<DragHandler> {
  await waitFor(() => expect(dragDropMock).toHaveBeenCalled())
  return dragDropMock.mock.calls[0][0] as unknown as DragHandler
}

/** No command that reads or stages a package was sent. */
function expectNothingStaged() {
  const commands = (invokeMock.mock.calls as unknown[][]).map((c) => String(c[0]))
  expect(commands.filter((c) => c === 'read_file' || /^plugin_(stage|pick|commit)/.test(c))).toEqual([])
  expect(seam.staged).toEqual([])
}

describe('desktop: a plugin package', () => {
  beforeEach((ctx) => {
    requiresPreview(ctx, 'plugins')
    seam.off = false
    seam.staged.length = 0
  })

  it('a dropped one shows the notice, not the unsupported-file toast', async () => {
    await renderAndLoad()
    const h = await dragHandler()
    act(() => h({ payload: { type: 'drop', paths: ['/tmp/a b/TOOL.HEWPLUGIN'], position: { x: 1, y: 1 } } }))
    expect(await screen.findByText(NOTICE)).toBeInTheDocument()
    expect(screen.queryByText(UNSUPPORTED)).toBeNull()
    expect(mockScene.load).not.toHaveBeenCalled()
    expectNothingStaged()
  })

  it('Open Plugins asks the shell for the Plugins side', async () => {
    await renderAndLoad()
    const h = await dragHandler()
    act(() => h({ payload: { type: 'drop', paths: ['/tmp/tool.hewplugin'], position: { x: 1, y: 1 } } }))
    fireEvent.click(await screen.findByRole('button', { name: 'Open Plugins' }))
    await waitFor(() => expect(invokeMock).toHaveBeenCalledWith('open_library_window', { side: 'plugins' }))
    expectNothingStaged()
  })

  // The welcome screen is the modal sheet a desktop model window can be under
  // when a file is dropped.
  it('with a modal sheet open, Open Plugins asks the shell only once the sheet has closed', async () => {
    setShowWelcome(true)
    await renderAndLoad()
    const start = await screen.findByRole('button', { name: /^start modeling$/i })
    const h = await dragHandler()
    const opened = () => (invokeMock.mock.calls as unknown[][]).filter((c) => c[0] === 'open_library_window')
    for (let i = 0; i < 2; i++) {
      act(() => h({ payload: { type: 'drop', paths: ['/tmp/tool.hewplugin'], position: { x: 1, y: 1 } } }))
      fireEvent.click(await screen.findByRole('button', { name: 'Open Plugins' }))
      expect(screen.queryByText(NOTICE)).toBeNull()
    }
    await new Promise((r) => setTimeout(r, 50))
    expect(opened()).toEqual([])
    expect(start).toBeInTheDocument()
    fireEvent.click(start)
    await waitFor(() => expect(opened()).toHaveLength(1))
    expect(opened()[0][1]).toEqual({ side: 'plugins' })
    await new Promise((r) => setTimeout(r, 50))
    expect(opened()).toHaveLength(1)
  })

  // The shell focuses a Library window that is already open.
  it('sends the same request again when the Plugins side is already open', async () => {
    await renderAndLoad()
    const h = await dragHandler()
    const opened = () => (invokeMock.mock.calls as unknown[][]).filter((c) => c[0] === 'open_library_window')
    for (const times of [1, 2]) {
      act(() => h({ payload: { type: 'drop', paths: ['/tmp/tool.hewplugin'], position: { x: 1, y: 1 } } }))
      fireEvent.click(await screen.findByRole('button', { name: 'Open Plugins' }))
      await waitFor(() => expect(opened()).toHaveLength(times))
    }
    expect(opened()[1][1]).toEqual({ side: 'plugins' })
  })

  it('a second launch (or macOS open) with one shows the notice', async () => {
    await renderAndLoad()
    await waitFor(() => expect(webviewListenMock.mock.calls.map((c) => c[0])).toContain('plugin-package-opened'))
    const handler = webviewListenMock.mock.calls.find((c) => c[0] === 'plugin-package-opened')![1]
    act(() => handler({ payload: '' }))
    expect(await screen.findByText(NOTICE)).toBeInTheDocument()
    expect(screen.getByRole('button', { name: 'Open Plugins' })).toBeInTheDocument()
    expectNothingStaged()
  })

  it('one on the command line of a cold start shows the notice', async () => {
    const before = invokeMock.getMockImplementation()!
    invokeMock.mockImplementation(async (cmd: string) => (cmd === 'take_pending_package_notice' ? true : before(cmd)))
    await renderAndLoad()
    expect(await screen.findByText(NOTICE)).toBeInTheDocument()
    expect(mockScene.load).not.toHaveBeenCalled()
    expectNothingStaged()
  })

  it('a cold start with no package shows no notice', async () => {
    await renderAndLoad()
    await dragHandler()
    await new Promise((r) => setTimeout(r, 50))
    expect(screen.queryByText(NOTICE)).toBeNull()
  })
})
