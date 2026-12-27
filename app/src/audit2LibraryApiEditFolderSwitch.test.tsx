/** Saving a Library item edit after the Library folder changed (desktop). */
import { readFile } from 'node:fs/promises'
import { dirname, resolve } from 'node:path'
import { fileURLToPath } from 'node:url'
import { act, fireEvent, render, screen, waitFor } from '@testing-library/react'
import { beforeAll, beforeEach, describe, expect, it, vi } from 'vitest'
import init, { Scene, version } from './wasm/pkg/wasm_api.js'
import { readItemSummary } from './library/itemFiles'
import { buildLibraryItem } from './library/libraryModel'
import { setShowWelcome } from './settings/welcomeScreen'

const ITEM = 'Models/chair.hew'
const OPENED = '/lib-a/Models/chair.hew'

/** The desktop shell, in memory: the Library folder and ordinary files. */
const probe = vi.hoisted(() => {
  const state = {
    windowEvents: new Map<string, (e: { payload: string }) => void>(),
    events: new Map<string, (e: { payload: unknown }) => void>(),
    library: new Map<string, Uint8Array>(),
    libraryWrites: 0,
    documentWrites: [] as string[],
    /** False once another Library folder has been chosen. */
    openedIsInLibrary: true,
    asked: 0,
    activeTool: '',
    /** True once the opened file has been deleted. */
    deleted: false,
    reads: [] as string[],
    /** The shell's write-approved paths, and what was written to them. */
    writeApproved: new Set<string>(),
    fileWrites: [] as string[],
    fileBytes: new Uint8Array(),
    /** The file the item was opened from, once its folder is not the Library. */
    openedBytes: new Uint8Array(),
    scene: undefined as any,
    material: undefined as bigint | undefined,
    sample: undefined as ((id: bigint) => void) | undefined,
    changed: undefined as (() => void) | undefined,
  }
  const buffer = (b: Uint8Array): ArrayBuffer => new Uint8Array(b).buffer
  const invoke = async (cmd: string, args?: any, options?: any): Promise<unknown> => {
    switch (cmd) {
      case 'get_recents':
      case 'list_windows':
      case 'plugin_list':
        return []
      case 'take_pending_open':
      case 'take_pending_recovery':
      case 'take_pending_window_open':
      case 'updater_available':
        return null
      case 'library_get_dir':
        return state.openedIsInLibrary ? '/lib-a' : '/lib-b'
      case 'library_list':
        return [...state.library].map(([name, b]) => ({ name, size: b.length, mtime_ms: 0 }))
      case 'library_read':
        return buffer(state.library.get(args.name)!)
      case 'library_write':
        state.libraryWrites += 1
        state.library.set(decodeURIComponent(options.headers.name), new Uint8Array(args))
        return undefined
      case 'library_item_path': {
        // As the shell does: write approval only for a path opened for Edit.
        const path = state.openedIsInLibrary ? OPENED : `/lib-b/${args.name}`
        if (args.edit === true) state.writeApproved.add(path)
        return path
      }
      case 'write_file_bytes': {
        const path = decodeURIComponent(options.headers.path)
        if (!state.writeApproved.has(path)) throw new Error(`write_file_bytes: "${path}" is not a user-approved path`)
        state.fileWrites.push(path)
        state.fileBytes = new Uint8Array(args)
        if (path === OPENED) state.openedBytes = state.fileBytes
        return undefined
      }
      case 'library_name_for_path':
        if (!state.openedIsInLibrary) return args.path.startsWith('/lib-b/') ? args.path.slice(7) : null
        return !state.deleted && args.path === OPENED ? ITEM : null
      case 'read_file':
        state.reads.push(args.path)
        if (args.path.startsWith('/lib-b/')) return buffer(state.library.get(args.path.slice(7))!)
        if (state.deleted) throw new Error('read_file: no such file')
        return buffer(state.openedIsInLibrary ? state.library.get(ITEM)! : state.openedBytes)
      case 'write_file':
        state.documentWrites.push(String(args?.path ?? options?.headers?.path ?? ''))
        return undefined
      default:
        return undefined
    }
  }
  Object.defineProperty(window, '__TAURI_INTERNALS__', {
    value: { invoke, transformCallback: () => 0 },
    configurable: true,
  })
  return Object.assign(state, { invoke })
})

vi.mock('@tauri-apps/api/core', () => ({ invoke: probe.invoke }))
vi.mock('@tauri-apps/api/event', () => ({
  listen: async (name: string, handler: (e: { payload: unknown }) => void) => {
    probe.events.set(name, handler)
    return () => {}
  },
  emit: async () => {},
}))
vi.mock('@tauri-apps/api/webviewWindow', () => ({
  getCurrentWebviewWindow: () => ({
    label: 'main',
    listen: async (name: string, handler: (e: { payload: string }) => void) => {
      probe.windowEvents.set(name, handler)
      return () => {}
    },
  }),
}))
vi.mock('@tauri-apps/api/webview', () => ({
  getCurrentWebview: () => ({ onDragDropEvent: async () => () => {} }),
}))
vi.mock('@tauri-apps/api/window', () => ({
  getCurrentWindow: () => ({
    label: 'main',
    setTitle: async () => {},
    close: async () => {},
    destroy: async () => {},
    onFocusChanged: async () => () => {},
    onCloseRequested: async () => () => {},
  }),
  getAllWindows: async () => [],
}))
vi.mock('@tauri-apps/plugin-dialog', () => ({
  ask: async () => {
    probe.asked += 1
    return false
  },
}))
vi.mock('@tauri-apps/plugin-opener', () => ({ openUrl: async () => {} }))
vi.mock('@tauri-apps/plugin-clipboard-manager', () => ({ readText: async () => '', writeText: async () => {} }))
vi.mock('./wasm/loader', () => ({
  loadKernel: async () => ({ version, demo_mesh: vi.fn(), newScene: () => new Scene() }),
}))
vi.mock('./viewport/Viewport', async (importOriginal) => ({
  ...(await importOriginal<typeof import('./viewport/Viewport')>()),
  default: (p: {
    activeTool: string
    wasmScene?: unknown
    currentMaterialId?: bigint
    onSampleMaterial?: (id: bigint) => void
    onDocumentChanged?: () => void
  }) => {
    probe.activeTool = p.activeTool
    probe.scene = p.wasmScene
    probe.material = p.currentMaterialId
    probe.sample = p.onSampleMaterial
    probe.changed = p.onDocumentChanged
    return null
  },
}))

import App from './App'

const settle = (ms = 300) => act(() => new Promise<void>((r) => setTimeout(r, ms)))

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
  probe.openedIsInLibrary = true
  probe.deleted = false
  probe.library.clear()
  probe.reads.length = 0
  probe.writeApproved.clear()
  probe.fileWrites.length = 0
  probe.libraryWrites = 0
})

const OTHER_ID = '22222222-2222-4222-8222-222222222222'

function itemBytes(savedAt: string, scene = new Scene(), id = '11111111-1111-4111-8111-111111111111'): Uint8Array {
  const meta = { id, name: 'Chair', savedAt }
  return new Uint8Array(scene.extract_document_item(JSON.stringify(meta)))
}

function addBox(scene: Scene): bigint {
  const sketch = scene.begin_sketch_on_plane(0, 0, 0, 0, 0, 1)
  const c = [[0, 0], [1, 0], [1, 1], [0, 1]]
  c.forEach((a, i) => {
    const b = c[(i + 1) % 4]
    scene.sketch_add_segment(sketch, a[0], a[1], 0, b[0], b[1], 0)
  })
  return scene.extrude_region(sketch, scene.sketch_regions(sketch)[0], 1)
}

/** A window with the Library item open for editing. */
async function editingWindow(bytes = itemBytes('2026-01-01T00:00:00.000Z')) {
  probe.library.set(ITEM, bytes)
  probe.openedBytes = new Uint8Array(bytes)
  const view = render(<App />)
  await waitFor(() => {
    expect(probe.windowEvents.has('library-action')).toBe(true)
    expect(probe.windowEvents.has('menu-action')).toBe(true)
    expect(probe.activeTool).not.toBe('')
  }, { timeout: 15_000 })
  await settle()
  act(() => probe.windowEvents.get('library-action')!({ payload: JSON.stringify({ action: 'edit', fileName: ITEM }) }))
  await waitFor(() => expect(view.container.ownerDocument.body.textContent).toContain('from the Library'))
  await settle()
  return view
}

const save = async (): Promise<void> => {
  act(() => probe.windowEvents.get('menu-action')!({ payload: 'save' }))
  await settle(600)
}

describe('saving a Library item after the Library folder was changed', () => {
  // Finding A-01:
  it('does not overwrite the same-named item in the new folder', async () => {
    await editingWindow()
    // Another folder is chosen; its copy of the item is newer.
    const newer = itemBytes('2026-06-01T00:00:00.000Z')
    probe.openedIsInLibrary = false
    probe.library.set(ITEM, newer)
    await save()
    expect(probe.library.get(ITEM)).toEqual(newer)
  })
})

describe('saving a Library item after an unrelated folder was chosen', () => {
  it('writes the file the item was opened from, and nothing in the new folder', async () => {
    const view = await editingWindow()
    const newer = itemBytes('2026-06-01T00:00:00.000Z')
    probe.openedIsInLibrary = false
    probe.library.set(ITEM, newer)
    probe.libraryWrites = 0
    act(() => {
      addBox(probe.scene)
      probe.changed!()
    })
    await settle()
    await save()
    expect(view.container.ownerDocument.body.textContent).not.toContain('Save failed')
    expect(probe.fileWrites).toEqual([OPENED])
    const written = await readItemSummary(probe.fileBytes)
    const item = buildLibraryItem({ fileName: ITEM, size: probe.fileBytes.length, mtimeMs: 0 }, written, '')
    expect(item.meta.id).toBe('11111111-1111-4111-8111-111111111111')
    expect(item.meta.name).toBe('Chair')
    expect(probe.libraryWrites).toBe(0)
    expect(probe.library.get(ITEM)).toEqual(newer)
  })

  it('stamps the saved time on every save, as it does in the Library folder', async () => {
    await editingWindow()
    probe.openedIsInLibrary = false
    probe.library.set(ITEM, itemBytes('2026-06-01T00:00:00.000Z', new Scene(), OTHER_ID))
    const savedAt = async (): Promise<string> => {
      const item = buildLibraryItem({ fileName: ITEM, size: probe.fileBytes.length, mtimeMs: 0 }, await readItemSummary(probe.fileBytes), '')
      expect(item.meta.id).toBe('11111111-1111-4111-8111-111111111111')
      return item.meta.savedAt!
    }
    const before = new Date().toISOString()
    await save()
    const first = await savedAt()
    expect(first >= before).toBe(true)
    act(() => {
      addBox(probe.scene)
      probe.changed!()
    })
    await settle()
    await save()
    expect(await savedAt() > first).toBe(true)
    expect(probe.fileWrites).toEqual([OPENED, OPENED])
    expect(probe.libraryWrites).toBe(0)
  })

  it('keeps its own name in the title, not that of the same-named item there', async () => {
    await editingWindow()
    expect(document.title).toContain('Chair')
    probe.openedIsInLibrary = false
    probe.library.set(ITEM, new Uint8Array(new Scene().extract_document_item(JSON.stringify({ id: OTHER_ID, name: 'Leg' }))))
    act(() => probe.events.get('library-changed')!({ payload: undefined }))
    await settle(600)
    expect(document.title).not.toContain('Leg')
    expect(document.title).toContain('Chair')
  })
})

describe('saving a Library item that was deleted, after the folder was changed', () => {
  it('asks before saving it back, and overwrites nothing', async () => {
    const view = await editingWindow()
    const other = itemBytes('2026-06-01T00:00:00.000Z', new Scene(), OTHER_ID)
    probe.deleted = true
    probe.openedIsInLibrary = false
    probe.library.set(ITEM, other)
    await save()
    const page = view.container.ownerDocument.body
    expect(page.textContent).toContain('This Library item is gone')
    fireEvent.click(screen.getByRole('button', { name: 'Save back to Library' }))
    await settle(600)
    expect(probe.library.get(ITEM)).toEqual(other)
    expect(probe.library.has('Models/chair-2.hew')).toBe(true)
    expect(probe.documentWrites).toEqual([])
  })

  it('binds the window to the written file, so Revert reads it', async () => {
    await editingWindow()
    probe.deleted = true
    probe.openedIsInLibrary = false
    probe.library.clear()
    await save()
    fireEvent.click(screen.getByRole('button', { name: 'Save back to Library' }))
    await settle(600)
    act(() => {
      addBox(probe.scene)
      probe.changed!()
    })
    await settle()
    act(() => probe.windowEvents.get('menu-action')!({ payload: 'revert-to-saved' }))
    await settle()
    probe.reads.length = 0
    fireEvent.click(screen.getByRole('button', { name: 'Revert' }))
    await settle(600)
    expect(probe.reads).toContain(`/lib-b/${ITEM}`)
    expect(probe.scene.object_ids().length).toBe(0)
  })

  it('writes a moved item in place without asking', async () => {
    const view = await editingWindow()
    const moved = itemBytes('2026-01-01T00:00:00.000Z')
    probe.deleted = true
    probe.openedIsInLibrary = false
    probe.library.set(ITEM, moved)
    probe.libraryWrites = 0
    await save()
    expect(view.container.ownerDocument.body.textContent).not.toContain('This Library item is gone')
    expect(probe.libraryWrites).toBeGreaterThan(0)
    expect(probe.library.get(ITEM)).not.toEqual(moved)
    expect(probe.library.has('Models/chair-2.hew')).toBe(false)
  })

  it('does not take a name that differs only in case', async () => {
    await editingWindow()
    const other = itemBytes('2026-06-01T00:00:00.000Z', new Scene(), OTHER_ID)
    probe.deleted = true
    probe.openedIsInLibrary = false
    probe.library.clear()
    probe.library.set('Models/Chair.hew', other)
    await save()
    fireEvent.click(screen.getByRole('button', { name: 'Save back to Library' }))
    await settle(600)
    expect(probe.library.has(ITEM)).toBe(false)
    expect(probe.library.has('Models/chair-2.hew')).toBe(true)
  })
})

describe('Revert to Saved', () => {
  it('keeps the paint material in hand', async () => {
    const source = new Scene()
    const box = addBox(source)
    const red = source.add_material('Red', 255, 0, 0, 255)
    source.set_object_material(box, red)
    await editingWindow(itemBytes('2026-01-01T00:00:00.000Z', source))
    const material = probe.scene.material_ids()[0] as bigint
    act(() => probe.sample!(material))
    act(() => {
      const blue = probe.scene.add_material('Blue', 0, 0, 255, 255)
      probe.scene.set_object_material(probe.scene.object_ids()[0], blue)
      probe.changed!()
    })
    await settle()
    act(() => probe.windowEvents.get('menu-action')!({ payload: 'revert-to-saved' }))
    await settle()
    fireEvent.click(screen.getByRole('button', { name: 'Revert' }))
    await settle(600)
    expect(probe.scene.material_ids().length).toBe(1)
    expect(probe.material).toBe(material)
  })
})
