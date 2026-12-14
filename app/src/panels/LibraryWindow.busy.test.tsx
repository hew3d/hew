/**
 * The desktop Library window while a plugin command holds the document
 * (lost-actions D18). It is a separate webview, so its own busy store never
 * fills: the document window sends the reason with each placements push
 * (`busyReason`, a string while held, `null` when free). Insert, open, edit,
 * paint, add to palette and use profile are then disabled with that reason,
 * the keyboard and double-click shortcuts dispatch nothing, and the native
 * item menu lists Edit and Open as Document disabled.
 *
 * `setBusy` is never called here: what this window knows, it was told. The
 * sending half is `App.libraryBridgeBusy.test.tsx`.
 */
import { act, fireEvent, render, screen, waitFor, within } from '@testing-library/react'
import { beforeEach, describe, expect, it, vi } from 'vitest'
import { getBusy } from '../api/busyState'
import { expectOff, REASON } from '../test/busyKit'
import { requiresPreview } from '../test/requiresPreview'
import type { LibraryItemSummary } from '../library/types'

interface MenuEntry {
  id: string
  disabled?: boolean
}

const fx = vi.hoisted(() => ({
  files: new Map<string, Uint8Array>(),
  summaries: new Map<string, unknown>(),
  /** Actions this window sent to the document window. */
  dispatched: [] as string[],
  menus: [] as { id: string; disabled?: boolean }[][],
  events: new Map<string, (e: { payload: string }) => void>(),
  /** The native menu's pick listener; registered once for the module. */
  menuPick: null as null | ((e: { payload: string }) => void),
}))
const bytesFor = (marker: string): Uint8Array => new TextEncoder().encode(marker)

vi.mock('@tauri-apps/api/core', () => ({
  invoke: vi.fn(async (cmd: string, args?: { payload?: string; entries?: MenuEntry[] }) => {
    if (cmd === 'library_dispatch') fx.dispatched.push((JSON.parse(args!.payload!) as { action: string }).action)
    if (cmd === 'library_popup_menu') fx.menus.push(args!.entries!)
    return true
  }),
}))
vi.mock('@tauri-apps/api/event', () => ({
  emit: vi.fn(async () => {}),
  listen: vi.fn(async (name: string, handler: (e: { payload: string }) => void) => {
    fx.events.set(name, handler)
    return () => {}
  }),
}))
vi.mock('@tauri-apps/api/window', () => ({ getCurrentWindow: () => ({ close: vi.fn() }) }))
vi.mock('@tauri-apps/api/webviewWindow', () => ({
  getCurrentWebviewWindow: () => ({
    label: 'library',
    listen: async (name: string, handler: (e: { payload: string }) => void) => {
      if (name === 'library-menu') fx.menuPick = handler
      return () => {}
    },
  }),
}))
vi.mock('../clipboard/useTextFieldMenuActions', () => ({ useTextFieldMenuActions: () => {} }))
vi.mock('../library/sourcesDeps', () => ({ defaultSourcesBinding: () => undefined }))
vi.mock('../io/libraryStore', () => ({
  libraryStore: () => ({
    available: () => true,
    folderInfo: async () => ({ path: '~/Hew Library' }),
    chooseFolder: async () => null,
    list: async () => Array.from(fx.files, ([fileName, b]) => ({ fileName, size: b.length, mtimeMs: 1_700_000_000_000 })),
    read: async (name: string) => fx.files.get(name) as Uint8Array,
    write: async () => {},
    remove: async () => {},
    readThumbnail: async () => null,
    writeThumbnail: async () => {},
    reveal: async () => {},
    capabilities: () => ({ canReveal: true, canChooseFolder: true, canDownload: false }),
    webStorage: async () => ({ mode: 'browser', needsReconnect: false }),
    reconnect: async () => true,
    subscribe: () => () => {},
  }),
}))
vi.mock('../library/profiles', () => ({
  bundledProfiles: async () => [{ id: 'builtin:ogee', name: 'Ogee', shape: {} }],
  profileShapeOfBytes: async () => null,
  profileThumbnailPng: async () => new Uint8Array(),
}))
vi.mock('../library/itemFiles', () => ({
  readItemSummary: async (b: Uint8Array) => fx.summaries.get(new TextDecoder().decode(b)),
  renderItemThumbnail: async () => new Uint8Array([1]),
  updateItemMeta: async (b: Uint8Array) => b,
  readItemAsset: async () => new Uint8Array([9]),
  sha256Hex: async (b: Uint8Array) => `hash-${new TextDecoder().decode(b)}`,
}))
vi.mock('./library/gridMeasure', () => ({ measureGridColumns: () => 3 }))

URL.createObjectURL = () => 'blob:mock'
URL.revokeObjectURL = () => {}

import { LibraryWindow } from './LibraryWindow'

function summary(over: Partial<LibraryItemSummary>): LibraryItemSummary {
  return {
    format_version: 1, objects: 0, materials: 0, components: 0, instances: 0, groups: 0, world_sketches: 0,
    annotations: 0, guides: 0, first_component_name: null, first_component_sid: null, first_root_name: null,
    doc_attrs: {}, material_entries: [], profile_chain_only: false, ...over,
  }
}
const CHAIR = summary({ objects: 1, components: 1, instances: 1, doc_attrs: { 'hew.library': { id: 'c', name: 'Theater Chair' } } })
const OAK = summary({
  materials: 1,
  material_entries: [{ name: 'Oak', color: [180, 140, 90, 255], texture_asset: null, texture_format: null, texture_world_size: null, content_hash: '1' }],
  doc_attrs: { 'hew.library': { id: 'o', name: 'Oak' } },
})
const HOUSE = summary({ objects: 5, groups: 2, materials: 2, doc_attrs: { 'hew.library': { id: 'h', name: 'Little House' } } })

beforeEach(() => {
  fx.files.clear()
  fx.summaries.clear()
  fx.dispatched.length = 0
  fx.menus.length = 0
  fx.events.clear()
  for (const [marker, s] of [['chair', CHAIR], ['oak', OAK], ['house', HOUSE]] as const) {
    fx.files.set(`${marker}.hew`, bytesFor(marker))
    fx.summaries.set(marker, s)
  }
  localStorage.removeItem('hew.library.view')
})

/** The document window's push, as the shell forwards it. */
async function push(busyReason: string | null): Promise<void> {
  await waitFor(() => expect(fx.events.has('library-placements-json')).toBe(true))
  await act(async () => {
    fx.events.get('library-placements-json')!({
      payload: JSON.stringify({ placements: {}, linkStates: {}, paletteHashes: [], busyReason }),
    })
  })
}

const grid = (): HTMLElement => screen.queryByRole('listbox') ?? screen.getByRole('grid')
const entryFor = (name: string): HTMLElement => within(grid()).getByText(name).closest('[data-filename]') as HTMLElement
const detail = (): HTMLElement => document.querySelector('.hwlib__detail') as HTMLElement

async function showAll(wait: string): Promise<void> {
  fireEvent.click(screen.getByRole('tab', { name: /^all/i }))
  await waitFor(() => within(grid()).getByText(wait))
  await waitFor(() => within(grid()).getByText('Little House'))
}

async function openWindow(select: string): Promise<void> {
  render(<LibraryWindow />)
  await showAll(select)
  fireEvent.click(entryFor(select))
  await waitFor(() => expect(detail().querySelector('.hwlib__name-input')).not.toBeNull())
}

/** Lets the dialog's async item reads and menu promise settle. */
const settle = (): Promise<void> => act(() => new Promise<void>((r) => setTimeout(r, 30)))

const ITEMS = [
  ['Theater Chair', 'Insert', ['Insert', 'Open as document', 'Edit']],
  ['Oak', 'Paint', ['Paint', 'Add to palette']],
  ['Little House', 'Open', ['Open as document', 'Insert', 'Edit']],
] as const

describe('document_busy: the desktop Library window', () => {
  it.each(ITEMS)('%s: the detail pane actions are disabled with the reason sent', async (name, _tile, labels) => {
    await openWindow(name)
    const buttons = labels.map((label) => within(detail()).getByRole('button', { name: label }))
    await push(REASON)
    expect(getBusy(), 'this window has no busy state of its own').toBeNull()
    for (const b of buttons) {
      expectOff(b)
      fireEvent.click(b)
    }
    await settle()
    expect(fx.dispatched).toEqual([])
  })

  it.each(ITEMS)('%s: the tile action is disabled; double-click and Enter send nothing', async (name, tile) => {
    await openWindow(name)
    const entry = entryFor(name)
    const action = within(entry).getByRole('button', { name: tile })
    await push(REASON)
    expectOff(action)
    fireEvent.click(action)
    fireEvent.doubleClick(entry)
    fireEvent.keyDown(document, { key: 'Enter' })
    fireEvent.keyDown(document, { key: 'Enter', ctrlKey: true })
    await settle()
    expect(fx.dispatched).toEqual([])
  })

  it('a window opened during a run is told before its items are chosen', async () => {
    render(<LibraryWindow />)
    await push(REASON)
    await showAll('Theater Chair')
    fireEvent.click(entryFor('Theater Chair'))
    await waitFor(() => expect(detail().querySelector('.hwlib__name-input')).not.toBeNull())
    expectOff(within(detail()).getByRole('button', { name: 'Insert' }))
    expectOff(within(entryFor('Theater Chair')).getByRole('button', { name: 'Insert' }))
  })

  it('a built-in profile: Use is disabled with the reason', async (ctx) => {
    requiresPreview(ctx, 'fillet')
    render(<LibraryWindow />)
    await showAll('Ogee')
    fireEvent.click(entryFor('Ogee'))
    const use = await waitFor(() => within(detail()).getByRole('button', { name: 'Use' }))
    await push(REASON)
    expectOff(use)
    fireEvent.click(use)
    fireEvent.doubleClick(entryFor('Ogee'))
    fireEvent.keyDown(document, { key: 'Enter' })
    await settle()
    expect(fx.dispatched).toEqual([])
  })

  /** The native item menu for the chair, as handed to the shell. */
  async function nativeMenu(): Promise<MenuEntry[]> {
    const before = fx.menus.length
    fireEvent.contextMenu(entryFor('Theater Chair'))
    await waitFor(() => expect(fx.menus.length).toBe(before + 1))
    return fx.menus[before]
  }
  const disabledIds = (entries: MenuEntry[]): string[] => entries.filter((e) => e.disabled === true).map((e) => e.id)

  it('the native item menu lists Edit and Open as Document disabled, and nothing else', async () => {
    await openWindow('Theater Chair')
    expect(disabledIds(await nativeMenu())).toEqual([])
    await push(REASON)
    const entries = await nativeMenu()
    expect(entries.map((e) => e.id)).toEqual(expect.arrayContaining(['edit', 'open', 'rename', 'delete']))
    expect(disabledIds(entries).sort()).toEqual(['edit', 'open'])
  })

  it.each(['edit', 'open'])('a native menu already open when the run starts: picking %s sends nothing', async (pick) => {
    await openWindow('Theater Chair')
    await nativeMenu()
    await waitFor(() => expect(fx.menuPick).not.toBeNull())
    await push(REASON)
    await act(async () => fx.menuPick!({ payload: pick }))
    await settle()
    expect(fx.dispatched).toEqual([])
  })

  it('a null reason frees the controls again', async () => {
    await openWindow('Theater Chair')
    await push(REASON)
    await push(null)
    const insert = within(detail()).getByRole('button', { name: 'Insert' })
    expect(insert).not.toBeDisabled()
    expect(insert.getAttribute('title') ?? '').not.toContain(REASON)
    fireEvent.click(insert)
    await waitFor(() => expect(fx.dispatched).toEqual(['insert']))
    expect(disabledIds(await nativeMenu())).toEqual([])
  })
})
