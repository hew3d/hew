/**
 * The Library while a plugin command holds the document (lost-actions D5,
 * D10, D16, D17): insert, open, edit, paint, add to palette, use profile and
 * the model-update actions are disabled with the reason, on the tile, the
 * list row, the detail pane and the item menu; the double-click and Enter
 * shortcuts pulse the busy notice and do nothing. Browsing and managing the
 * Library's own files is untouched.
 *
 * Every spec renders first and takes the document second.
 */
import { act, fireEvent, render, screen, waitFor, within } from '@testing-library/react'
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest'
import { setBusy } from '../api/busyState'
import { expectOff, expectPulse, hold, release } from '../test/busyKit'
import type { LibraryItem, LibraryItemSummary } from '../library/types'
import type { LibraryLink } from '../library/libraryUpdates'
import { LibraryDialog } from './LibraryDialog'
import { LibraryUpdateBar } from './LibraryUpdateBar'
import { LibraryUpdateReview } from './LibraryUpdateReview'
import { LibraryTile } from './library/LibraryTile'
import { LibraryListRow } from './library/LibraryListRow'

const fx = vi.hoisted(() => ({
  files: new Map<string, Uint8Array>(),
  summaries: new Map<string, unknown>(),
}))
const bytesFor = (marker: string): Uint8Array => new TextEncoder().encode(marker)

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
  bundledProfiles: async () => [],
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
  for (const [marker, s] of [['chair', CHAIR], ['oak', OAK], ['house', HOUSE]] as const) {
    fx.files.set(`${marker}.hew`, bytesFor(marker))
    fx.summaries.set(marker, s)
  }
  localStorage.removeItem('hew.library.view')
})
afterEach(() => act(() => setBusy(null)))

// --------------------------------------------------------------------------
// The whole dialog
// --------------------------------------------------------------------------

function dialogProps() {
  return {
    open: true,
    onClose: vi.fn(),
    placements: {},
    onInsert: vi.fn(),
    onOpenAsDocument: vi.fn(),
    onEdit: vi.fn(),
    onPaintWith: vi.fn(),
    onAddToPalette: vi.fn(),
  }
}
type Props = ReturnType<typeof dialogProps>
const writeCallbacks = (p: Props) => [p.onInsert, p.onOpenAsDocument, p.onEdit, p.onPaintWith, p.onAddToPalette]
const expectNothingRan = (p: Props): void => {
  for (const cb of writeCallbacks(p)) expect(cb).not.toHaveBeenCalled()
}

const grid = (): HTMLElement => screen.queryByRole('listbox') ?? screen.getByRole('grid')
const entryFor = (name: string): HTMLElement => within(grid()).getByText(name).closest('[data-filename]') as HTMLElement
const detail = (): HTMLElement => document.querySelector('.hwlib__detail') as HTMLElement

async function openDialog(select: string): Promise<Props> {
  const props = dialogProps()
  render(<LibraryDialog {...props} />)
  fireEvent.click(screen.getByRole('tab', { name: /^all/i }))
  await waitFor(() => within(grid()).getByText(select))
  await waitFor(() => within(grid()).getByText('Little House'))
  fireEvent.click(entryFor(select))
  await waitFor(() => expect(detail().querySelector('.hwlib__name-input')).not.toBeNull())
  return props
}

const ITEMS = [
  ['Theater Chair', 'Insert', ['Insert', 'Open as document', 'Edit']],
  ['Oak', 'Paint', ['Paint', 'Add to palette']],
  ['Little House', 'Open', ['Open as document', 'Insert', 'Edit']],
] as const

describe('document_busy: Library dialog', () => {
  it.each(ITEMS)('%s: the detail pane actions are disabled with the reason', async (name, _tile, labels) => {
    const props = await openDialog(name)
    const buttons = labels.map((label) => within(detail()).getByRole('button', { name: label }))
    hold()
    for (const b of buttons) {
      expectOff(b)
      fireEvent.click(b)
    }
    expectNothingRan(props)
  })

  it.each(ITEMS)('%s: the tile action is disabled; double-click and Enter pulse and do nothing', async (name, tile) => {
    const props = await openDialog(name)
    const entry = entryFor(name)
    const action = within(entry).getByRole('button', { name: tile })
    hold()
    expectOff(action)
    fireEvent.click(action)
    expectPulse(() => fireEvent.doubleClick(entry))
    expectPulse(() => fireEvent.keyDown(document, { key: 'Enter' }))
    expectPulse(() => fireEvent.keyDown(document, { key: 'Enter', ctrlKey: true }))
    expectNothingRan(props)
  })

  it('the item menu opens, with Edit and Open as document disabled and the file actions not', async () => {
    const props = await openDialog('Theater Chair')
    hold()
    fireEvent.click(within(entryFor('Theater Chair')).getByRole('button', { name: 'Theater Chair actions' }))
    const menu = screen.getByRole('menu')
    for (const label of ['Edit', 'Open as document']) {
      const item = within(menu).getByRole('button', { name: label })
      expectOff(item)
      fireEvent.click(item)
    }
    expectNothingRan(props)
    for (const label of ['Rename', 'Add to collection', 'Delete from library…']) {
      expect(within(menu).getByRole('button', { name: label })).not.toBeDisabled()
    }
  })

  it('a menu already open greys when busy begins', async () => {
    await openDialog('Theater Chair')
    fireEvent.contextMenu(entryFor('Theater Chair'))
    const menu = screen.getByRole('menu')
    hold()
    expectOff(within(menu).getByRole('button', { name: 'Edit' }))
    expectOff(within(menu).getByRole('button', { name: 'Open as document' }))
  })

  it('list view: Enter and double-click pulse and do nothing', async () => {
    localStorage.setItem('hew.library.view', 'list')
    const props = await openDialog('Theater Chair')
    const entry = entryFor('Theater Chair')
    expect(entry.getAttribute('role')).toBe('row')
    hold()
    expectPulse(() => fireEvent.doubleClick(entry))
    expectPulse(() => fireEvent.keyDown(document, { key: 'Enter' }))
    expectNothingRan(props)
  })

  it('actions work again once the command ends', async () => {
    const props = await openDialog('Theater Chair')
    hold()
    release()
    const insert = within(detail()).getByRole('button', { name: 'Insert' })
    expect(insert).not.toBeDisabled()
    fireEvent.click(insert)
    expect(props.onInsert).toHaveBeenCalledOnce()
  })
})

// --------------------------------------------------------------------------
// Tile and list row on their own
// --------------------------------------------------------------------------

const ITEM = {
  file: { fileName: 'chair.hew', size: 5, mtimeMs: 0 },
  summary: CHAIR,
  meta: { id: 'c', name: 'Theater Chair' },
  contentHash: 'h',
  displayName: 'Theater Chair',
  category: 'component',
} as unknown as LibraryItem

function entryProps() {
  return {
    item: ITEM,
    thumbUrl: null,
    textureUrl: null,
    selected: false,
    placementCount: 0,
    inPalette: false,
    onSelect: vi.fn(),
    onActivateDefault: vi.fn(),
    onOpenMenu: vi.fn(),
  }
}

describe('document_busy: Library tile and list row', () => {
  it('tile: the hover action is disabled, double-click pulses, selecting and the menu still work', () => {
    const p = entryProps()
    render(<LibraryTile {...p} defaultActionLabel="Insert" />)
    const tile = screen.getByRole('option')
    const action = screen.getByRole('button', { name: 'Insert' })
    hold()
    expectOff(action)
    fireEvent.click(action)
    expectPulse(() => fireEvent.doubleClick(tile))
    expect(p.onActivateDefault).not.toHaveBeenCalled()
    fireEvent.click(tile)
    expect(p.onSelect).toHaveBeenCalled()
    fireEvent.contextMenu(tile)
    expect(p.onOpenMenu).toHaveBeenCalledOnce()
  })

  it('list row: double-click pulses, selecting and the menu still work', () => {
    const p = entryProps()
    render(<LibraryListRow {...p} widths={{ name: 200, type: 100 }} />)
    const rowEl = screen.getByRole('row')
    hold()
    expectPulse(() => fireEvent.doubleClick(rowEl))
    expect(p.onActivateDefault).not.toHaveBeenCalled()
    fireEvent.click(screen.getByRole('button', { name: 'Theater Chair actions' }))
    expect(p.onSelect).toHaveBeenCalled()
    expect(p.onOpenMenu).toHaveBeenCalledOnce()
  })
})

// --------------------------------------------------------------------------
// Updating the model's parts from the Library
// --------------------------------------------------------------------------

describe('document_busy: Library updates', () => {
  it('the update bar: Update All is disabled with the reason', () => {
    const onUpdateAll = vi.fn()
    render(<LibraryUpdateBar count={2} onUpdateAll={onUpdateAll} onReview={vi.fn()} onLater={vi.fn()} />)
    const all = screen.getByTestId('library-update-all')
    hold()
    expectOff(all)
    fireEvent.click(all)
    expect(onUpdateAll).not.toHaveBeenCalled()
    expect(screen.getByTestId('library-update-later')).not.toBeDisabled()
  })

  it('the Review list: both update buttons are disabled with the reason', () => {
    const links: LibraryLink[] = [
      { definition: '1', item: 'a', name: 'Oak leg', state: 'library_newer', copies: 1, locked: false, mine: 'p1:a', theirs: 'p1:b' },
    ]
    const onUpdateSelected = vi.fn()
    const onUpdateAllNewer = vi.fn()
    render(
      <LibraryUpdateReview links={links} outcome={null} outcomeLinks={[]} busy={false}
        onUpdateSelected={onUpdateSelected} onUpdateAllNewer={onUpdateAllNewer} onClose={vi.fn()} />,
    )
    const buttons = [screen.getByTestId('library-review-update-newer'), screen.getByTestId('library-review-update-selected')]
    hold()
    for (const b of buttons) {
      expectOff(b)
      fireEvent.click(b)
    }
    expect(onUpdateSelected).not.toHaveBeenCalled()
    expect(onUpdateAllNewer).not.toHaveBeenCalled()
    expect(screen.getByTestId('library-review-close')).not.toBeDisabled()
  })
})
