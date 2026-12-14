/**
 * App — the doors to plugin management (docs/design/plugins/
 * LIBRARY-PLUGINS-SIDE.md D20 and D34): "Manage plugins…" in the web Settings
 * modal and in the Windows Settings page, and where the update mark shows.
 * (Mock setup copied from App.toastCodePanic.test.tsx.)
 *
 * The Plugins switch is stored before anything loads: Settings decides its
 * tabs once, when it is first imported.
 */

import { render, screen, fireEvent, waitFor, within, act } from '@testing-library/react'
import { afterEach, describe, expect, it, vi, beforeEach } from 'vitest'
import { settingsInstaller } from './plugins/settingsPluginsKit'
import { requiresPreview } from './test/requiresPreview'

const seam = vi.hoisted(() => {
  localStorage.setItem('hew.settings.preview', JSON.stringify({ off: [], on: ['plugins'] }))
  return {
    inst: null as unknown,
    tauri: false,
    windows: false,
    mac: false,
    /** Answers `loaderEnabled('plugins')` with no. */
    off: false,
    // The Windows Settings page also reads the shell's server setting.
    invoke: vi.fn(async (cmd: string, _args?: unknown): Promise<unknown> =>
      cmd === 'get_server_setting' ? { mode: 'cloud', origin: 'https://hew3d.com', uploadKey: '' } : undefined,
    ),
  }
})

const menubar = () => within(screen.getByTestId('menu-bar'))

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

// The Viewport renders a marker inside the drop target and hands App a
// fake API whose armImagePlacement the tests observe.
const armImagePlacement = vi.fn()
const viewportToast: { current: ((m: string, c?: string) => void) | undefined } = { current: undefined }
vi.mock('./viewport/Viewport', () => ({
  default: vi.fn((props: { apiRef?: { current: unknown }; onToast?: (m: string, c?: string) => void }) => {
    viewportToast.current = props.onToast
    if (props.apiRef !== undefined) {
      props.apiRef.current = {
        armImagePlacement,
        setFramingInset: vi.fn(),
        refreshScene: vi.fn(),
        notifyLoaded: vi.fn(),
        zoomExtents: vi.fn(),
      }
    }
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
      open: vi.fn(),
      save: vi.fn(),
      saveAs: vi.fn(),
      openForImport: vi.fn(),
      openAny: vi.fn(),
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
  getCurrentWebviewWindow: () => ({ listen: async () => () => {} }),
}))

vi.mock('./io/recents', () => ({
  listRecents: vi.fn(async () => []),
  recordRecent: vi.fn(async () => undefined),
}))

import App from './App'
import { setShowWelcome } from './settings/welcomeScreen'
import { setTrayLayout, DEFAULT_TRAY_LAYOUT } from './settings/trayLayout'

const DOT = '[data-plugin-update-dot]'

beforeEach((ctx) => requiresPreview(ctx, 'plugins'))
beforeEach(() => {
  vi.clearAllMocks()
  seam.inst = settingsInstaller().inst
  seam.tauri = false
  seam.windows = false
  seam.mac = false
  seam.off = false
  localStorage.removeItem('hew.plugin.updates')
  setTrayLayout(DEFAULT_TRAY_LAYOUT)
  setShowWelcome(false)
})
afterEach(() => {
  seam.tauri = false
  seam.windows = false
  seam.mac = false
})

async function renderAndLoad() {
  render(<App />)
  await waitFor(() => screen.getByTitle('Rectangle (R)'), { timeout: 2000 })
}

const settingsDialog = () => screen.queryByRole('dialog', { name: 'Settings' })
const libraryDialog = () => screen.queryByRole('dialog', { name: 'Library' })
const gear = () => screen.getByRole('button', { name: 'Settings' })
const railLibrary = () => screen.getByRole('button', { name: 'Library' })

describe('App — Manage plugins… in Settings', () => {
  it('in the web Settings modal closes Settings and opens the Library on Plugins', async () => {
    await renderAndLoad()
    fireEvent.click(gear())
    fireEvent.click(within(settingsDialog()!).getByRole('tab', { name: /^Plugins/ }))
    fireEvent.click(await screen.findByRole('button', { name: 'Manage plugins…' }))
    expect(settingsDialog()).toBeNull()
    expect(libraryDialog()).toBeInTheDocument()
    expect(await screen.findByTestId('plugins-side-stub')).toBeInTheDocument()
  })

  it('in the Windows Settings page closes Settings and asks the shell for the Plugins side', async () => {
    seam.tauri = true
    seam.windows = true
    seam.inst = settingsInstaller({ tier: 'desktop' }).inst
    await renderAndLoad()
    fireEvent.click(gear())
    expect(settingsDialog()).toBeInTheDocument()
    fireEvent.click(await screen.findByRole('button', { name: 'Manage plugins…' }))
    expect(settingsDialog()).toBeNull()
    const opened = () => seam.invoke.mock.calls.filter(([cmd]) => cmd === 'open_library_window')
    await waitFor(() => expect(opened()).toHaveLength(1))
    expect(opened()[0][1]).toEqual({ side: 'plugins' })
  })
})

describe('App — the update mark', () => {
  /** Another window writes the count. */
  function writtenElsewhere(count: number) {
    act(() => {
      localStorage.setItem('hew.plugin.updates', String(count))
      window.dispatchEvent(new StorageEvent('storage', { key: 'hew.plugin.updates', newValue: String(count) }))
    })
  }

  it('is on the tool rail’s Library row and not on the gear, and follows other windows', async () => {
    localStorage.setItem('hew.plugin.updates', '1')
    await renderAndLoad()
    expect(gear().querySelector(DOT)).toBeNull()
    expect(railLibrary().querySelector(DOT)).not.toBeNull()
    expect(document.querySelectorAll(DOT)).toHaveLength(1)
    writtenElsewhere(0)
    expect(document.querySelector(DOT)).toBeNull()
    writtenElsewhere(2)
    expect(railLibrary().querySelector(DOT)).not.toBeNull()
  })

  it('is on the Plugins segment of the Library’s switch', async () => {
    localStorage.setItem('hew.plugin.updates', '1')
    await renderAndLoad()
    fireEvent.click(railLibrary())
    const sides = within(within(libraryDialog()!).getByTestId('library-side-switch'))
    const plugins = sides.getByRole('button', { name: 'Plugins' })
    expect(plugins.querySelector(DOT)).not.toBeNull()
    expect(sides.getByRole('button', { name: 'Library' }).querySelector(DOT)).toBeNull()
    expect(plugins).toHaveTextContent(/^Plugins$/)
    writtenElsewhere(0)
    expect(plugins.querySelector(DOT)).toBeNull()
  })

  it('is nowhere with no update', async () => {
    await renderAndLoad()
    fireEvent.click(railLibrary())
    expect(within(libraryDialog()!).getByTestId('library-side-switch')).toBeInTheDocument()
    expect(document.querySelector(DOT)).toBeNull()
  })

  it('is nowhere while the Plugins switch is off', async () => {
    seam.off = true
    localStorage.setItem('hew.plugin.updates', '1')
    await renderAndLoad()
    expect(document.querySelector(DOT)).toBeNull()
  })
})

// The shell builds the native item greyed (main.rs); this push from the
// document window (macOS) is what enables it.
describe('App — the native Plugins item', () => {
  it.each([
    ['on', true],
    ['off', false],
  ])('is enabled by the menu push only with the switch %s', async (_name, enabled) => {
    seam.tauri = true
    seam.mac = true
    seam.off = !enabled
    await renderAndLoad()
    await waitFor(() => {
      const pushes = seam.invoke.mock.calls.filter(([cmd]) => cmd === 'sync_menu_state')
      const last = pushes[pushes.length - 1]?.[1] as { enabled: Record<string, boolean> } | undefined
      expect(last?.enabled['win-plugins']).toBe(enabled)
    })
  })
})
