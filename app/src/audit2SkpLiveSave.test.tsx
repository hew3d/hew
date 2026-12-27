/**
 * The live API's `hew.doc.save` of a SketchUp file (audit ids SKP-3, SKP-16).
 * The mock scene is App.test.tsx's, with the SketchUp save added.
 */
import { render, screen, waitFor, act, fireEvent, within } from '@testing-library/react'
import { beforeEach, describe, expect, it, vi } from 'vitest'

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
  // Nothing edits the document during these saves.
  at_saved_mark: () => true,
  mark_saved: vi.fn(),
  // `.skp` document source (crash-recovery persistence): none for these tests.
  skp_source: vi.fn(() => undefined),
  set_skp_source: vi.fn(),
  commit_skp_save: vi.fn(),
  save_skp: vi.fn(),
  export_skp: vi.fn(),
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
  loadKernel: vi.fn(() => Promise.resolve({ version: () => '0.1.0-test', demo_mesh: vi.fn(), newScene: () => mockScene })),
}))
vi.mock('./wasm/kernelMemory', () => ({ kernelMemoryBytes: vi.fn(() => null), setKernelMemory: vi.fn() }))
vi.mock('./viewport/Viewport', () => ({ default: vi.fn(() => null) }))
vi.mock('./io/fileHost', async (importOriginal) => {
  const actual = await importOriginal<typeof import('./io/fileHost')>()
  return { ...actual, makeFileHost: vi.fn(actual.makeFileHost) }
})
const liveBridge = vi.hoisted(() => ({
  runOp: null as null | ((op: string, args: Record<string, unknown>) => Promise<{ ok: boolean; refusal?: string }>),
}))
vi.mock('./api/liveBridge', async (importOriginal) => {
  const actual = await importOriginal<typeof import('./api/liveBridge')>()
  return {
    ...actual,
    installLiveBridge: vi.fn((deps: { runOp?: typeof liveBridge.runOp }) => {
      liveBridge.runOp = deps.runOp ?? null
      return () => {}
    }),
  }
})
vi.mock('./io/recents', () => ({ listRecents: vi.fn(async () => []), recordRecent: vi.fn(async () => undefined) }))

import App from './App'
import { makeFileHost, type FileHost, type FileRef } from './io/fileHost'
import { setShowWelcome } from './settings/welcomeScreen'

// The kernel's one staged-source slot: `save_skp` fills it, `commit_skp_save`
// takes it as the document's source.
const slot = { pending: '', committed: '' }
let save: ReturnType<typeof vi.fn<(bytes: Uint8Array, ref: FileRef) => Promise<FileRef>>>

beforeEach(async () => {
  setShowWelcome(false)
  slot.pending = ''
  slot.committed = ''
  mockScene.save_skp.mockReset().mockImplementation((target: unknown) => {
    slot.pending = String(target)
    return { bytes: new Uint8Array([1]), simplified: ['a curve was simplified'], writer_notes: ['a style was left out'] }
  })
  mockScene.export_skp.mockReset().mockReturnValue({ bytes: new Uint8Array([1]), simplified: ['a curve was simplified'], writer_notes: ['a style was left out'] })
  mockScene.commit_skp_save.mockReset().mockImplementation(() => {
    slot.committed = slot.pending
  })
  save = vi.fn(async (_bytes: Uint8Array, ref: FileRef) => ref)
  vi.mocked(makeFileHost).mockReturnValue({ open: vi.fn(), save, saveAs: vi.fn(), openForImport: vi.fn(), openAny: vi.fn(), exportBinary: vi.fn() } as unknown as FileHost)
})

async function renderAndLoad() {
  render(<App />)
  await waitFor(() => screen.getByTitle('Rectangle (R)'), { timeout: 2000 })
  await waitFor(() => expect(liveBridge.runOp).not.toBeNull())
}

describe('live hew.doc.save to a SketchUp file', () => {
  it('keeps the source of the save in flight when a copy is saved during its write', async () => {
    await renderAndLoad()
    let finishWrite: () => void = () => {}
    save.mockImplementationOnce((_bytes, ref) => new Promise<FileRef>((r) => { finishWrite = () => r(ref) }))
    let first!: Promise<unknown>
    let copy!: Promise<unknown>
    await act(async () => { first = liveBridge.runOp!('save', { path: '/tmp/doc.skp' }) })
    await waitFor(() => expect(save).toHaveBeenCalledTimes(1))
    const stagedByFirst = slot.pending
    await act(async () => { copy = liveBridge.runOp!('save', { path: '/tmp/old.skp', format: 'skp2017', copy: true }) })
    await act(async () => {
      finishWrite()
      await first
      await copy
    })
    expect(mockScene.commit_skp_save).toHaveBeenCalledOnce()
    expect(slot.committed).toBe(stagedByFirst)
  })

  it.each([
    ['as a copy', { path: '/tmp/copy.skp', copy: true }],
    ['to a path', { path: '/tmp/doc.skp' }],
  ])('returns what the file could not hold when saving %s', async (_name, args) => {
    await renderAndLoad()
    let reply: unknown
    await act(async () => { reply = await liveBridge.runOp!('save', args) })
    expect(save).toHaveBeenCalledOnce()
    expect(reply).toMatchObject({ ok: true })
    const text = JSON.stringify(reply)
    expect(text).toContain('a curve was simplified')
    expect(text).toContain('a style was left out')
  })

  it.each([
    ['as a copy', { path: '/tmp/copy.skp', copy: true }],
    ['to a path', { path: '/tmp/doc.skp' }],
  ])('sends both loss lists, empty, when nothing was lost saving %s', async (_name, args) => {
    await renderAndLoad()
    mockScene.save_skp.mockReturnValue({ bytes: new Uint8Array([1]), simplified: [], writer_notes: [] })
    let reply: unknown
    await act(async () => { reply = await liveBridge.runOp!('save', args) })
    expect(reply).toEqual({ ok: true, simplified: [], writer_notes: [] })
  })

  it('sends no loss lists for a .hew, which holds everything', async () => {
    await renderAndLoad()
    let reply: unknown
    await act(async () => { reply = await liveBridge.runOp!('save', { path: '/tmp/doc.hew' }) })
    expect(reply).toEqual({ ok: true })
  })

  it('writes no copy without a path once another document has replaced the one asked about', async () => {
    await renderAndLoad()
    await act(async () => { await liveBridge.runOp!('save', { path: '/tmp/doc.hew' }) })
    let finishWrite: () => void = () => {}
    save.mockImplementationOnce((_bytes, ref) => new Promise<FileRef>((r) => { finishWrite = () => r(ref) }))
    let first!: Promise<unknown>
    let copy!: Promise<unknown>
    await act(async () => { first = liveBridge.runOp!('save', { path: '/tmp/doc.hew' }) })
    await waitFor(() => expect(save).toHaveBeenCalledTimes(2))
    await act(async () => { copy = liveBridge.runOp!('save', { copy: true }) })
    // File > New while both wait on the write.
    const menubar = () => within(screen.getByTestId('menu-bar'))
    fireEvent.click(screen.getByRole('button', { name: /^file$/i }))
    await act(async () => { fireEvent.mouseDown(menubar().getByText('New')) })
    let reply: unknown
    await act(async () => {
      finishWrite()
      await first
      reply = await copy
    })
    expect(mockScene.load).toHaveBeenCalled()
    expect(save).toHaveBeenCalledTimes(2)
    expect(reply).toMatchObject({ ok: false, refusal: 'save_failed' })
  })

  it('writes a waiting copy in the version the save ahead of it bound', async () => {
    await renderAndLoad()
    let finishWrite: () => void = () => {}
    save.mockImplementationOnce((_bytes, ref) => new Promise<FileRef>((r) => { finishWrite = () => r(ref) }))
    let first!: Promise<unknown>
    let copy!: Promise<unknown>
    await act(async () => { first = liveBridge.runOp!('save', { path: '/tmp/doc.skp', format: 'skp2017' }) })
    await waitFor(() => expect(save).toHaveBeenCalledTimes(1))
    await act(async () => { copy = liveBridge.runOp!('save', { path: '/tmp/old.skp', copy: true }) })
    await act(async () => {
      finishWrite()
      await first
      await copy
    })
    expect(save.mock.calls[1][1]).toMatchObject({ format: 'skp2017' })
  })
})
