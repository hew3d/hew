/**
 * The library folder card of the Mac's Library tab — component tests.
 *
 * The card binds to `libraryStore()` (io/libraryStore.ts), mocked here so
 * both branches are exercised deliberately rather than at the mercy of
 * jsdom's real (always-unavailable, since isTauri is false there) facade:
 * one case reproduces the store's own `available()` false shape — the same
 * one the real web build reports — the other a fully mocked available store
 * covering the folder-path display and the Change… button.
 */

import { screen, fireEvent, waitFor, within } from '@testing-library/react'
import { describe, expect, it, vi } from 'vitest'
import { renderTab } from './macKit'
import { libraryStore, type LibraryStore } from '../io/libraryStore'

vi.mock('../io/libraryStore', () => ({ libraryStore: vi.fn() }))

function unavailableStore(): LibraryStore {
  const fail = (): Promise<never> => Promise.reject(new Error('unavailable'))
  return {
    available: () => false,
    folderInfo: () => Promise.resolve({ path: null }),
    chooseFolder: () => Promise.resolve(null),
    list: () => Promise.resolve([]),
    read: fail,
    write: fail,
    remove: fail,
    readThumbnail: () => Promise.resolve(null),
    writeThumbnail: fail,
    reveal: fail,
    itemPath: () => Promise.resolve(null),
    nameForPath: () => Promise.resolve(null),
    capabilities: () => ({ canReveal: false, canChooseFolder: false, canDownload: false }),
    readSources: () => Promise.resolve(null),
    writeSources: fail,
    readSourceCache: () => Promise.resolve(null),
    writeSourceCache: fail,
    removeSourceCache: fail,
    subscribeSources: () => () => {},
    editingNames: () => Promise.resolve([]),
    subscribe: () => () => {},
  }
}

function availableStore(overrides: Partial<LibraryStore> = {}): LibraryStore {
  return {
    available: () => true,
    folderInfo: () => Promise.resolve({ path: '/Users/kurt/Hew Library' }),
    chooseFolder: () => Promise.resolve('/Users/kurt/New Library'),
    list: () => Promise.resolve([]),
    read: () => Promise.resolve(new Uint8Array()),
    write: () => Promise.resolve(),
    remove: () => Promise.resolve(),
    readThumbnail: () => Promise.resolve(null),
    writeThumbnail: () => Promise.resolve(),
    reveal: () => Promise.resolve(),
    itemPath: () => Promise.resolve(null),
    nameForPath: () => Promise.resolve(null),
    capabilities: () => ({ canReveal: true, canChooseFolder: true, canDownload: false }),
    readSources: () => Promise.resolve(null),
    writeSources: () => Promise.resolve(),
    readSourceCache: () => Promise.resolve(null),
    writeSourceCache: () => Promise.resolve(),
    removeSourceCache: () => Promise.resolve(),
    subscribeSources: () => () => {},
    editingNames: () => Promise.resolve([]),
    subscribe: () => () => {},
    ...overrides,
  }
}

const show = () => renderTab('Library')
const folder = () => document.getElementById('settings-library-folder')!
const path = () => screen.getByRole<HTMLInputElement>('textbox', { name: 'Library folder' })

describe('the library folder card', () => {
  it('web browser-storage mode: label, explanatory note, Change… enabled on Chromium', async () => {
    vi.mocked(libraryStore).mockReturnValue(
      availableStore({
        folderInfo: () => Promise.resolve({ path: 'Browser storage' }),
        webStorage: () => Promise.resolve({ mode: 'browser', needsReconnect: false }),
      }),
    )
    show()
    await waitFor(() => expect(within(folder()).getByDisplayValue('Browser storage')).toBeInTheDocument())
    expect(screen.getByText(/stored by this browser on this device/i)).toBeInTheDocument()
    expect(screen.getByRole('button', { name: 'Change…' })).toBeEnabled()
    // Own row (not inline — it crowded the path out of its box), disabled
    // while browser storage is already active.
    expect(screen.getByRole('button', { name: 'Use browser storage' })).toBeDisabled()
  })

  it('web browser-storage mode without a directory picker disables Change… (Firefox/Safari)', async () => {
    vi.mocked(libraryStore).mockReturnValue(
      availableStore({
        folderInfo: () => Promise.resolve({ path: 'Browser storage' }),
        capabilities: () => ({ canReveal: false, canChooseFolder: false, canDownload: true }),
        webStorage: () => Promise.resolve({ mode: 'browser', needsReconnect: false }),
      }),
    )
    show()
    await waitFor(() => expect(within(folder()).getByDisplayValue('Browser storage')).toBeInTheDocument())
    expect(screen.getByRole('button', { name: 'Change…' })).toBeDisabled()
    // The note explains WHY instead of leaving a mystery-disabled button.
    expect(screen.getByText(/doesn.t offer the folder-picker API/i)).toBeInTheDocument()
  })

  it('names the Brave flag when Brave is the reason the picker is missing', async () => {
    const nav = navigator as { brave?: unknown }
    nav.brave = { isBrave: () => Promise.resolve(true) }
    try {
      vi.mocked(libraryStore).mockReturnValue(
        availableStore({
          folderInfo: () => Promise.resolve({ path: 'Browser storage' }),
          capabilities: () => ({ canReveal: false, canChooseFolder: false, canDownload: true }),
          webStorage: () => Promise.resolve({ mode: 'browser', needsReconnect: false }),
        }),
      )
      show()
      await waitFor(() => expect(screen.getByText(/brave:\/\/flags/i)).toBeInTheDocument())
    } finally {
      delete nav.brave
    }
  })

  it('web bound-folder mode: shows the folder note and switches back via Use browser storage', async () => {
    const useBrowserStorage = vi.fn().mockResolvedValue(undefined)
    vi.mocked(libraryStore).mockReturnValue(
      availableStore({
        folderInfo: () => Promise.resolve({ path: 'Hew Library' }),
        webStorage: () => Promise.resolve({ mode: 'folder', needsReconnect: false }),
        useBrowserStorage,
      }),
    )
    show()
    await waitFor(() =>
      expect(screen.getByRole('button', { name: 'Use browser storage' })).toBeInTheDocument(),
    )
    expect(screen.getByText(/ordinary \.hew files in the folder you picked/i)).toBeInTheDocument()
    expect(screen.getByRole('button', { name: 'Use browser storage' })).toBeEnabled()
    fireEvent.click(screen.getByRole('button', { name: 'Use browser storage' }))
    expect(useBrowserStorage).toHaveBeenCalledOnce()
    await waitFor(() =>
      expect(screen.getByRole('button', { name: 'Use browser storage' })).toBeDisabled(),
    )
  })

  it('shows the disabled unavailable state when the store reports unavailable', () => {
    vi.mocked(libraryStore).mockReturnValue(unavailableStore())
    show()
    expect(path().closest('.hws-card')).toBe(folder())
    expect(screen.getByPlaceholderText('Not available')).toBeInTheDocument()
    expect(screen.getByText('The library is not available in this browser.')).toBeInTheDocument()
    expect(screen.getByRole('button', { name: 'Change…' })).toBeDisabled()
  })

  it('renders the configured path as the real absolute path in a read-only input, and calls chooseFolder when Change… is clicked', async () => {
    const chooseFolder = vi.fn().mockResolvedValue('/Users/kurt/New Library')
    vi.mocked(libraryStore).mockReturnValue(availableStore({ chooseFolder }))
    show()

    const input = path()
    await waitFor(() => {
      expect(input.value).toBe('/Users/kurt/Hew Library')
    })
    expect(input).toHaveAttribute('readonly')
    expect(input).not.toBeDisabled()

    fireEvent.click(screen.getByRole('button', { name: 'Change…' }))
    expect(chooseFolder).toHaveBeenCalledTimes(1)

    await waitFor(() => {
      expect(input.value).toBe('/Users/kurt/New Library')
    })
  })

  it('has no descriptive note text when a folder is configured', () => {
    vi.mocked(libraryStore).mockReturnValue(availableStore())
    show()
    expect(folder().querySelector('.hws-note')).toBeNull()
    expect(within(folder()).queryByText(/plain/i)).not.toBeInTheDocument()
    expect(within(folder()).queryByText(/sync it, back it up/i)).not.toBeInTheDocument()
  })

})

describe('the Library tab', () => {
  const open = () => {
    vi.mocked(libraryStore).mockReturnValue(availableStore())
    renderTab('Library')
  }

  it('has the folder block and no check switch inside it', () => {
    open()
    expect(folder()).toContainElement(path())
    expect(folder().querySelector('input[type="checkbox"], [role="switch"]')).toBeNull()
  })

  it('"Check the Library for newer parts" is on by default and saves at once', () => {
    localStorage.removeItem('hew.settings.checkLibraryUpdates')
    open()
    const box = screen.getByRole('switch', { name: 'Check the Library for newer parts' })
    expect(box).toBeChecked()
    fireEvent.click(box)
    expect(box).not.toBeChecked()
    expect(localStorage.getItem('hew.settings.checkLibraryUpdates')).toBe('false')
    fireEvent.click(box)
    expect(localStorage.getItem('hew.settings.checkLibraryUpdates')).toBe('true')
  })

  it('the setting says what off means: no checking by itself, still checks when a panel or the Save popover opens', () => {
    open()
    expect(screen.getByText(/With this off, Hew stops checking by itself/)).toHaveTextContent(
      /still checks when you open the Components panel or the Library, or save a part to the Library/,
    )
  })
})
