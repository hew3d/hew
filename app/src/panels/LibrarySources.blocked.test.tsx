/* oxlint-disable lingui/no-unlocalized-strings -- test fixtures */
/**
 * The Library window when a source cannot be added: the controls that would
 * add one are disabled, look disabled, and say why before the click.
 */

import { act, fireEvent, render, screen, waitFor, within } from '@testing-library/react'
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest'
import { LibraryDialog, type LibraryDialogProps } from './LibraryDialog'
import type { SourcesBinding } from '../library/sourcesDeps'
import {
  bump,
  itemBytes,
  makeEnv,
  noteOf,
  parseFake,
  parts,
  SRC,
  SRC2,
  uuid,
  type Env,
  type FakeStore,
} from '../library/sourcesTestKit'
import type { CatalogSourceEntry } from '../library/sources'
import { getCheckSources } from '../settings/checkSources'

// ---------------------------------------------------------------------------
// Mocks: the Library store is the kit's fake; item reading parses the kit's
// tiny item format; nothing touches wasm or the network.
// ---------------------------------------------------------------------------

const fx = vi.hoisted(() => ({
  store: null as unknown as FakeStore,
  unreadable: false,
  listeners: new Set<() => void>(),
  menuPicks: [] as (string | null)[],
  menuEntryCalls: [] as { id: string; label: string; separator?: boolean }[][],
}))

if (typeof URL.createObjectURL !== 'function') URL.createObjectURL = () => 'blob:mock'
if (typeof URL.revokeObjectURL !== 'function') URL.revokeObjectURL = () => {}

vi.mock('../io/libraryStore', () => ({
  libraryStore: () => ({
    available: () => true,
    folderInfo: async () => (fx.unreadable ? { path: null, unreadable: true } : { path: '~/Hew Library' }),
    chooseFolder: async () => null,
    list: () => fx.store.list(),
    read: (f: string) => fx.store.read(f),
    write: (f: string, b: Uint8Array) => fx.store.write(f, b),
    remove: (f: string) => fx.store.remove(f),
    readThumbnail: async () => null,
    writeThumbnail: async () => {},
    reveal: async () => {},
    capabilities: () => ({ canReveal: false, canChooseFolder: true, canDownload: true }),
    webStorage: async () => ({ mode: 'browser', needsReconnect: false }),
    subscribe: (l: () => void) => {
      fx.listeners.add(l)
      return () => fx.listeners.delete(l)
    },
  }),
}))
vi.mock('./library/gridMeasure', () => ({ measureGridColumns: () => 3 }))
vi.mock('../library/nativeChrome', () => ({
  nativeConfirm: async () => true,
  popupNativeMenu: async (entries: { id: string; label: string; separator?: boolean }[]) => {
    fx.menuEntryCalls.push(entries)
    return fx.menuPicks.shift() ?? null
  },
}))
vi.mock('../library/profiles', () => ({
  bundledProfiles: async () => [],
  profileShapeOfBytes: async () => null,
  profileThumbnailPng: async () => new Uint8Array(),
}))
vi.mock('../library/itemFiles', async () => {
  const kit = await import('../library/sourcesTestKit')
  return {
    readItemSummary: async (bytes: Uint8Array) => {
      const f = kit.parseFake(bytes)
      const material = f.lib.category === 'material'
      return {
        format_version: 1,
        objects: material ? 0 : 1,
        materials: material ? 1 : 0,
        components: material ? 0 : 1,
        instances: material ? 0 : 1,
        groups: 0,
        world_sketches: 0,
        annotations: 0,
        guides: 0,
        first_component_name: null,
        first_component_sid: null,
        first_root_name: null,
        doc_attrs: { 'hew.library': f.lib },
        material_entries: [],
        profile_chain_only: false,
      }
    },
    renderItemThumbnail: async () => null,
    updateItemMeta: async (bytes: Uint8Array) => bytes,
    readItemAsset: async () => new Uint8Array(),
    sha256Hex: async (bytes: Uint8Array) => kit.sha256(bytes),
  }
})

// ---------------------------------------------------------------------------
// Harness
// ---------------------------------------------------------------------------

const CATALOG_SNAPSHOT_BASE = 'https://catalog.example.test/data/'

let env: Env
let notify: () => void

function bindingFor(e: Env): SourcesBinding {
  const listeners = new Set<() => void>()
  notify = () => listeners.forEach((l) => l())
  return {
    sources: e.sources,
    available: () => e.fetcher.on,
    subscribe: (l) => {
      listeners.add(l)
      return () => listeners.delete(l)
    },
  }
}

function props(binding: SourcesBinding | undefined, over: Partial<LibraryDialogProps> = {}): LibraryDialogProps {
  return {
    open: true,
    onClose: vi.fn(),
    placements: {},
    onInsert: vi.fn(),
    onOpenAsDocument: vi.fn(),
    onPaintWith: vi.fn(),
    onAddToPalette: vi.fn(),
    ...(binding !== undefined ? { sources: binding } : {}),
    ...over,
  }
}

/** Publishes the catalog and one snapshot per entry (the index as the build read it). */
function publishCatalog(entries: Array<{ source: string; name: string; license?: string; author?: string; description?: string; items: number }>, removed: Array<{ source: string; reason: string; link?: string }> = []): void {
  const sources: CatalogSourceEntry[] = entries.map((e, i) => ({
    source: e.source,
    kind: 'github',
    name: e.name,
    ...(e.author !== undefined ? { author: e.author } : {}),
    ...(e.description !== undefined ? { description: e.description } : {}),
    ...(e.license !== undefined ? { license: e.license } : {}),
    items: e.items,
    bytes: 100,
    categories: { Components: e.items },
    stale: false,
    snapshot: `sources/s${i}.json`,
  }))
  env.server.publishCatalog({ sources, removed: removed.map((r) => ({ ...r, severity: 'removed' as const })) })
}

function publishSnapshot(i: number, name: string, items: ReturnType<typeof parts>): void {
  // The catalog's snapshot of a source is its index as the build read it.
  const pub = env.server.publish(`web:https://snap.example.test/s${i}/hew.json`, { name, license: 'MIT', items })
  env.server.put(`${CATALOG_SNAPSHOT_BASE}sources/s${i}.json`, new TextEncoder().encode(JSON.stringify(pub.index)))
}

async function openDialog(binding: SourcesBinding | undefined, over: Partial<LibraryDialogProps> = {}) {
  const p = props(binding, over)
  const utils = render(<LibraryDialog {...p} />)
  return { ...utils, p }
}

const sourcesBlock = (): HTMLElement => screen.getByTestId('library-sources')
const sourceRows = (): HTMLElement[] => screen.queryAllByTestId('library-source-row')
/** The Library's own grid, and a source's. */
const localGrid = (): HTMLElement => screen.getByRole('listbox', { name: /^Library items in/ })
const sourceGrid = (): HTMLElement => screen.getByRole('listbox', { name: /^Items in/ })
const localTile = (name: string): HTMLElement => within(localGrid()).getByText(name).closest('[role="option"]') as HTMLElement
const sourceTile = (name: string): HTMLElement => within(sourceGrid()).getByText(name).closest('[role="option"]') as HTMLElement

beforeEach(() => {
  env = makeEnv()
  fx.store = env.store
  fx.listeners.clear()
  fx.menuPicks = []
  fx.menuEntryCalls = []
  localStorage.removeItem('hew.library.view')
  localStorage.removeItem('hew.settings.checkSources')
  Object.defineProperty(window, 'matchMedia', { value: undefined, configurable: true, writable: true })
})

afterEach(() => {
  env.assertClean()
})

beforeEach(() => {
  fx.unreadable = false
})

const DAMAGED = /Your list of sources \(\.sources\.json in the Library folder\) is damaged/
const damage = (): void => {
  env.store.readSources = async () => new TextEncoder().encode('{nonsense')
}
const open = () => render(<LibraryDialog {...props(bindingFor(env))} />)

describe('While the Library setting cannot be read', () => {
  it('disables Add a source and every catalog and preview Add, and says why', async () => {
    publishCatalog([{ source: SRC, name: 'Hinges', license: 'MIT', items: 1 }])
    publishSnapshot(0, 'Hinges', parts(1))
    fx.unreadable = true
    open()
    const add = screen.getByTestId('library-add-source')
    await waitFor(() => expect(add).toBeDisabled())
    expect(add).toHaveAttribute('title', 'Hew could not read the Library setting')

    fireEvent.click(screen.getByTestId('library-browse-catalog'))
    expect(await screen.findByRole('button', { name: 'Add Hinges' })).toBeDisabled()
    expect(screen.getByTestId('library-catalog-blocked')).toHaveTextContent('Hew could not read the Library setting')

    fireEvent.click(screen.getByTestId('library-catalog-row'))
    await within(await waitFor(sourceGrid)).findByText('Part 1')
    expect(screen.getByRole('button', { name: 'Add this source' })).toBeDisabled()
    expect(screen.getByRole('button', { name: 'Add to my Library' })).toBeDisabled()
    expect(screen.getByRole('button', { name: 'Insert' })).toBeDisabled()
    expect(screen.getByTestId('source-blocked')).toHaveTextContent('Hew could not read the Library setting')
  })
})

describe('A sources file damaged while the Add dialog is open, unannounced', () => {
  it('leaves no Add to click once the source is looked up', async () => {
    env.server.publish(SRC, { name: 'Hinges', items: parts(1) })
    open()
    fireEvent.click(await screen.findByTestId('library-add-source'))
    const dialog = await screen.findByTestId('add-source-dialog')
    fireEvent.change(within(dialog).getByRole('textbox'), { target: { value: SRC } })
    damage()
    fireEvent.click(within(dialog).getByRole('button', { name: 'Look up' }))
    await within(dialog).findByTestId('add-source-facts')
    expect(within(dialog).getByRole('button', { name: 'Add' })).toBeDisabled()
    expect(within(dialog).getByTestId('add-source-blocked')).toHaveTextContent(DAMAGED)
  })
})

describe('Disabled Library buttons', () => {
  it('look disabled', async () => {
    publishCatalog([{ source: SRC, name: 'Hinges', license: 'MIT', items: 1 }])
    publishSnapshot(0, 'Hinges', parts(1))
    damage()
    open()
    await screen.findByTestId('library-sources-damaged')
    const looksDisabled = (el: HTMLElement): void => {
      expect(el).toBeDisabled()
      expect(getComputedStyle(el).opacity).toBe('0.5')
      expect(getComputedStyle(el).cursor).toBe('default')
    }
    looksDisabled(screen.getByTestId('library-add-source'))
    fireEvent.click(screen.getByTestId('library-browse-catalog'))
    looksDisabled(await screen.findByRole('button', { name: 'Add Hinges' }))
    fireEvent.click(screen.getByTestId('library-catalog-row'))
    await within(await waitFor(sourceGrid)).findByText('Part 1')
    looksDisabled(screen.getByRole('button', { name: 'Add to my Library' }))
    looksDisabled(screen.getByRole('button', { name: 'Insert' }))
  })
})
