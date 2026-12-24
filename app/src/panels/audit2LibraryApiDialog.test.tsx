/* oxlint-disable lingui/no-unlocalized-strings -- test fixtures */
/**
 * The Library dialog over the real browser library store, on in-memory
 * folders. Only the kernel-backed item readers are stubbed.
 */
import { act, fireEvent, render, screen, waitFor, within } from '@testing-library/react'
import { beforeEach, describe, expect, it, vi } from 'vitest'
import { LibraryDialog, type LibraryDialogProps } from './LibraryDialog'
import { makeWebLibraryStore } from '../io/webLibraryStore'
import type { LibraryStore } from '../io/libraryStore'
import { FakeDir, linkedChannels } from '../test/opfsFake'

const fx = vi.hoisted(() => ({ store: null as unknown }))

vi.mock('../io/libraryStore', () => ({ libraryStore: () => fx.store }))
vi.mock('../viewer/ModelViewer', () => ({
  ModelViewer: class {
    element = document.createElement('div')
    constructor(options: { container: HTMLElement }) {
      options.container.appendChild(this.element)
    }
    focus() {}
    load() { return Promise.resolve() }
    handleEscape() { return false }
    setTheme() {}
    setLength() {}
    setStrings() {}
    dispose() { this.element.remove() }
  },
}))
vi.mock('../library/profiles', () => ({
  bundledProfiles: async () => [],
  profileShapeOfBytes: async () => null,
  profileThumbnailPng: async () => new Uint8Array(),
}))
vi.mock('../library/itemFiles', () => {
  const text = (b: Uint8Array) => new TextDecoder().decode(b)
  return {
    // A marker "chair…" is a component, "oak…" a material.
    readItemSummary: async (bytes: Uint8Array) => {
      const oak = text(bytes).startsWith('oak')
      return {
        format_version: 1,
        objects: oak ? 0 : 1,
        materials: oak ? 1 : 0,
        components: oak ? 0 : 1,
        instances: oak ? 0 : 1,
        groups: 0,
        world_sketches: 0,
        annotations: 0,
        guides: 0,
        first_component_name: null,
        first_component_sid: null,
        first_root_name: null,
        doc_attrs: { 'hew.library': { id: oak ? 'src-oak' : 'src-chair', name: oak ? 'Oak' : 'Theater Chair' } },
        material_entries: oak
          ? [{ name: 'Oak', color: [180, 140, 90, 255], texture_asset: null, texture_format: null, texture_world_size: null, content_hash: '1234' }]
          : [],
        profile_chain_only: false,
      }
    },
    // A material has no model to draw (itemFiles.ts).
    renderItemThumbnail: async (bytes: Uint8Array) => (text(bytes).startsWith('oak') ? null : new Uint8Array([1, 2, 3, 4])),
    updateItemMeta: async (bytes: Uint8Array) => bytes,
    readItemAsset: async () => new Uint8Array([9]),
    sha256Hex: async (bytes: Uint8Array) => (text(bytes).startsWith('oak') ? 'bbbbbbbb' : 'aaaaaaaa'),
  }
})

URL.createObjectURL = () => 'blob:mock'
URL.revokeObjectURL = () => {}

const enc = (s: string) => new TextEncoder().encode(s)

/** Enough of IndexedDB for two stores to share their folder choice. */
function fakeIdb(): IDBFactory {
  const data = new Map<string, unknown>()
  const req = (result?: unknown) => ({ result, error: null, onsuccess: null as null | (() => void) })
  const db = {
    objectStoreNames: { contains: () => true },
    close: () => {},
    transaction: () => {
      const tx = {
        oncomplete: null as null | (() => void),
        objectStore: () => ({
          get: (key: string) => {
            const r = req(data.get(key))
            queueMicrotask(() => r.onsuccess?.())
            return r
          },
          put: (value: unknown, key: string) => {
            data.set(key, value)
            queueMicrotask(() => tx.oncomplete?.())
          },
        }),
      }
      return tx
    },
  }
  return {
    open: () => {
      const r = req(db)
      queueMicrotask(() => r.onsuccess?.())
      return r
    },
  } as unknown as IDBFactory
}

let library: FakeDir
let folderB: FakeDir
let otherTab: LibraryStore

beforeEach(() => {
  localStorage.clear()
  const opfs = new FakeDir('opfs')
  library = new FakeDir('library')
  opfs.dirs.set('library', library)
  folderB = new FakeDir('Folder B')
  const [here, there] = linkedChannels()
  const base = { idb: fakeIdb(), opfsRoot: async () => opfs as unknown as FileSystemDirectoryHandle, requestPersist: async () => true }
  fx.store = makeWebLibraryStore({ ...base, pickDirectory: null, channel: here })
  otherTab = makeWebLibraryStore({ ...base, pickDirectory: async () => folderB as unknown as FileSystemDirectoryHandle, channel: there })
})

function props(): LibraryDialogProps {
  return {
    open: true,
    onClose: vi.fn(),
    placements: {},
    onInsert: vi.fn(),
    onOpenAsDocument: vi.fn(),
    onPaintWith: vi.fn(),
    onAddToPalette: vi.fn(),
  }
}

async function openWith(marker: string): Promise<void> {
  library.files.set(`${marker}.hew`, { bytes: enc(marker), mtime: 1 })
  render(<LibraryDialog {...props()} />)
  // Select the tile; the detail pane follows it.
  const name = marker === 'oak' ? 'Oak' : 'Theater Chair'
  if (marker === 'oak') fireEvent.click(screen.getByRole('tab', { name: /materials/i }))
  fireEvent.click(await screen.findByRole('option', { name: new RegExp(name) }))
  await waitFor(() => expect(document.querySelector('.hwlib__detail:not(.hwlib__detail--empty)')).not.toBeNull())
}

const settle = () => act(() => new Promise<void>((r) => setTimeout(r, 50)))

describe('Library dialog', () => {
  // Finding A-09: a delete confirmed after a folder switch removes the file from the other folder.
  it('a delete confirmed after the folder changed does not remove the new folder\'s file', async () => {
    folderB.files.set('chair.hew', { bytes: enc('chair, the other folder'), mtime: 2 })
    await openWith('chair')
    fireEvent.click(screen.getByRole('button', { name: /delete from library/i }))
    await act(async () => {
      await otherTab.chooseFolder()
    })
    await settle()
    const confirm = screen.queryByRole('alertdialog')
    if (confirm !== null) fireEvent.click(within(confirm).getByRole('button', { name: /^delete$/i }))
    await settle()
    expect(folderB.files.has('chair.hew')).toBe(true)
  })

  // Finding A-21: an empty thumbnail cache file is used as the picture forever.
  it('an empty cached thumbnail is rendered again', async () => {
    const thumbs = new FakeDir('.thumbnails')
    library.dirs.set('.thumbnails', thumbs)
    thumbs.files.set('aaaaaaaa.png', { bytes: new Uint8Array(), mtime: 1 })
    await openWith('chair')
    await waitFor(() => expect(thumbs.files.get('aaaaaaaa.png')!.bytes.length).toBeGreaterThan(0))
  })

  // Finding A-23: "Re-render" on a material does nothing and says nothing.
  it('Re-render is either not offered for a material or visibly does something', async () => {
    await openWith('oak')
    await settle()
    const button = screen.queryByRole('button', { name: /re-render thumbnail/i })
    if (button === null) return
    const before = document.body.innerHTML
    fireEvent.click(button)
    await settle()
    expect(document.body.innerHTML).not.toBe(before)
  })

  // Finding A-36: a failed delete is reported as a failed save.
  it('a failed delete is not reported as a failure to save changes', async () => {
    await openWith('chair')
    library.removeEntry = async () => {
      throw new Error('file is locked')
    }
    fireEvent.click(screen.getByRole('button', { name: /delete from library/i }))
    fireEvent.click(within(screen.getByRole('alertdialog')).getByRole('button', { name: /^delete$/i }))
    const message = await screen.findByText(/file is locked/)
    expect(message.textContent).not.toMatch(/save changes/i)
  })
})
