/**
 * App, web: a `.hewplugin` handed to a model window (D26). It is never
 * staged and never touches the document; a notice says where plugins are
 * installed from and offers to open that place.
 * (Mock setup copied from App.dropUnsupported.test.tsx.)
 */

import { render, screen, fireEvent, createEvent, waitFor, within } from '@testing-library/react'
import { describe, expect, it, vi, beforeEach } from 'vitest'

// The Plugins switch is stored before anything loads.
const seam = vi.hoisted(() => {
  localStorage.setItem('hew.settings.preview', JSON.stringify({ off: [], on: ['plugins'] }))
  return { off: false, staged: [] as string[] }
})

const menubar = () => within(screen.getByTestId('menu-bar'))

const REPORT = {
  objects_created: 1, lines_added: 0, watertight: 1, leaky: 0,
  health: { objects: 0, solids: 0, flat_sheets: 0, bent_sheets: 0, cappable: 0, holes: 0, mixed: 0, non_manifold: 0, seam_families: 0 },
  skipped: [], textures_missing: [], warnings: [],
}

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
  // No running command holds the document (the real Scene always has busy()).
  busy: () => false,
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
  import_gltf: vi.fn(() => REPORT),
  import_dae: vi.fn(() => REPORT),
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
  open_skp_begin: vi.fn(() => { throw new Error('stop after begin') }),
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
vi.mock('./viewport/Viewport', () => ({
  default: vi.fn((props: { apiRef?: { current: unknown } }) => {
    if (props.apiRef !== undefined) {
      // Any viewport method the app calls is a no-op, except the ones observed.
      const base: Record<string, unknown> = { armImagePlacement }
      props.apiRef.current = new Proxy(base, {
        get: (t, k) => (k in t ? t[k as string] : typeof k === 'string' ? vi.fn() : undefined),
      })
    }
    return <div data-testid="viewport-stub" />
  }),
}))

const openImageMock = vi.fn()
const openAnyMock = vi.fn()
const openForImportMock = vi.fn()
vi.mock('./io/fileHost', async (importOriginal) => {
  const actual = await importOriginal<typeof import('./io/fileHost')>()
  return {
    ...actual,
    makeFileHost: () => ({
      open: vi.fn(),
      save: vi.fn(),
      saveAs: vi.fn(),
      openForImport: openForImportMock,
      openAny: openAnyMock,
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

vi.mock('./io/recents', () => ({
  listRecents: vi.fn(async () => []),
  recordRecent: vi.fn(async () => undefined),
}))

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
import { setShowWelcome } from './settings/welcomeScreen'
import { setTrayLayout, DEFAULT_TRAY_LAYOUT } from './settings/trayLayout'
import { UnsupportedFileError } from './io/fileHost'
import * as LogStore from './log/LogStore'

/** A PNG header `w` x `h` pixels (all Place Image reads). */
function png(w: number, h: number): Uint8Array<ArrayBuffer> {
  const be32 = (v: number) => [(v >>> 24) & 255, (v >>> 16) & 255, (v >>> 8) & 255, v & 255]
  return new Uint8Array([0x89, 0x50, 0x4e, 0x47, 0x0d, 0x0a, 0x1a, 0x0a, 0, 0, 0, 13, 0x49, 0x48, 0x44, 0x52, ...be32(w), ...be32(h), 8, 6, 0, 0, 0])
}

beforeEach(() => {
  vi.clearAllMocks()
  setTrayLayout(DEFAULT_TRAY_LAYOUT)
  setShowWelcome(false)
})

async function renderAndLoad() {
  render(<App />)
  await waitFor(() => screen.getByTitle('Rectangle (R)'), { timeout: 2000 })
}

function dropFiles(files: File[], at = { clientX: 120, clientY: 80 }) {
  const target = screen.getByTestId('viewport-stub').parentElement as HTMLElement
  // jsdom has no DragEvent, so the pointer position is set by hand.
  const ev = createEvent.drop(target, { dataTransfer: { files, items: [] } })
  Object.defineProperty(ev, 'clientX', { value: at.clientX })
  Object.defineProperty(ev, 'clientY', { value: at.clientY })
  fireEvent(target, ev)
}




const NOTICE = 'Plugins are installed from the Library.'
const UNSUPPORTED = 'Hew cannot open this kind of file.'
const pkg = (name = 'tool.hewplugin') => new File([new Uint8Array([0x50, 0x4b, 3, 4])], name)
const libraryDialog = () => screen.queryByRole('dialog', { name: 'Library' })

describe('web drop: a plugin package', () => {
  beforeEach((ctx) => {
    requiresPreview(ctx, 'plugins')
    seam.off = false
    seam.staged.length = 0
    LogStore.clear()
  })

  it('shows the notice, not the unsupported-file toast, and stages and loads nothing', async () => {
    await renderAndLoad()
    dropFiles([pkg('Tool.HewPlugin')])
    expect(await screen.findByText(NOTICE)).toBeInTheDocument()
    expect(screen.getByRole('button', { name: 'Open Plugins' })).toBeInTheDocument()
    expect(screen.queryByText(UNSUPPORTED)).toBeNull()
    expect(LogStore.getEntries().map((e) => e.message).join('\n')).not.toContain('UnsupportedFileType')
    expect(mockScene.load).not.toHaveBeenCalled()
    expect(seam.staged).toEqual([])
  })

  it('Open Plugins opens the Library on its Plugins side', async () => {
    await renderAndLoad()
    dropFiles([pkg()])
    fireEvent.click(await screen.findByRole('button', { name: 'Open Plugins' }))
    expect(libraryDialog()).toBeInTheDocument()
    expect(await screen.findByTestId('plugins-side-stub')).toBeInTheDocument()
    expect(seam.staged).toEqual([])
  })

  it('beside a model: the model opens and the notice shows', async () => {
    await renderAndLoad()
    dropFiles([pkg(), new File([new Uint8Array([1, 2, 3])], 'model.hew')])
    await waitFor(() => expect(mockScene.load).toHaveBeenCalledTimes(1))
    expect(await screen.findByText(NOTICE)).toBeInTheDocument()
    expect(screen.queryByText(UNSUPPORTED)).toBeNull()
    expect(seam.staged).toEqual([])
  })

  const settings = () => screen.queryByRole('dialog', { name: 'Settings' })
  const openSettings = () => fireEvent.click(screen.getByRole('button', { name: 'Settings' }))
  /** The scrim around the Settings sheet closes it. */
  const closeSettings = () => fireEvent.click(settings()!.parentElement!)
  const openButton = () => screen.findByRole('button', { name: 'Open Plugins' })

  it('with a modal sheet open, Open Plugins closes the notice and opens nothing until the sheet closes', async () => {
    await renderAndLoad()
    openSettings()
    dropFiles([pkg()])
    // The notice shows at once.
    fireEvent.click(await openButton())
    expect(screen.queryByText(NOTICE)).toBeNull()
    expect(libraryDialog()).toBeNull()
    expect(settings()).toBeInTheDocument()
    closeSettings()
    expect(await screen.findByTestId('plugins-side-stub')).toBeInTheDocument()
    expect(screen.getAllByRole('dialog', { name: 'Library' })).toHaveLength(1)
  })

  it('a second drop and press adds no second pending open', async () => {
    await renderAndLoad()
    openSettings()
    dropFiles([pkg()])
    fireEvent.click(await openButton())
    dropFiles([pkg()])
    fireEvent.click(await openButton())
    expect(libraryDialog()).toBeNull()
    closeSettings()
    await screen.findByTestId('plugins-side-stub')
    expect(screen.getAllByRole('dialog', { name: 'Library' })).toHaveLength(1)
    // Closed once, it stays closed through another sheet.
    fireEvent.keyDown(libraryDialog()!, { key: 'Escape' })
    await waitFor(() => expect(libraryDialog()).toBeNull())
    openSettings()
    closeSettings()
    await new Promise((r) => setTimeout(r, 50))
    expect(libraryDialog()).toBeNull()
  })

  it('a notice left unpressed leaves nothing to open', async () => {
    await renderAndLoad()
    openSettings()
    dropFiles([pkg()])
    await openButton()
    closeSettings()
    await new Promise((r) => setTimeout(r, 50))
    expect(libraryDialog()).toBeNull()
  })

  it('with the Library already open, selects its Plugins side and opens no second one', async () => {
    await renderAndLoad()
    fireEvent.click(screen.getByRole('button', { name: 'Library' }))
    expect(libraryDialog()).toBeInTheDocument()
    expect(screen.queryByTestId('plugins-side-stub')).toBeNull()
    dropFiles([pkg()])
    fireEvent.click(await openButton())
    expect(await screen.findByTestId('plugins-side-stub')).toBeInTheDocument()
    expect(screen.getAllByRole('dialog', { name: 'Library' })).toHaveLength(1)
  })

  it('with the Plugins switch off it is the unsupported file it is today', async () => {
    seam.off = true
    await renderAndLoad()
    dropFiles([pkg()])
    expect(await screen.findByText(UNSUPPORTED)).toBeInTheDocument()
    expect(screen.queryByText(NOTICE)).toBeNull()
    expect(seam.staged).toEqual([])
  })
})
