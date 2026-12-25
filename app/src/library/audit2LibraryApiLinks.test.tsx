/* oxlint-disable lingui/no-unlocalized-strings -- test fixtures */
import { renderHook, waitFor } from '@testing-library/react'
import { describe, expect, it, vi } from 'vitest'
import { useLibraryLinks, type UseLibraryLinksOptions } from './useLibraryLinks'
import { libraryStore, type LibraryStore } from '../io/libraryStore'
import type { Scene as WasmScene } from '../wasm/loader'

vi.mock('../io/libraryStore', () => ({ libraryStore: vi.fn() }))
vi.mock('./itemFiles', () => ({
  readItemSummary: vi.fn(async (bytes: Uint8Array) => JSON.parse(new TextDecoder().decode(bytes))),
  sha256Hex: vi.fn(async (bytes: Uint8Array) => new TextDecoder().decode(bytes)),
}))

const item = (print: string): Uint8Array =>
  new TextEncoder().encode(
    JSON.stringify({ material_entries: [], first_component_name: 'a', first_component_sid: '7', doc_attrs: { 'hew.library': { id: 'a', prints: { '7': print } } } }),
  )

describe('library link check', () => {
  // Finding A-26: the desktop scan cache serves old prints for a same-size, same-mtime replacement.
  // Held: finding A-26.
  it.fails('a file replaced with the same size and time is read again', async () => {
    const mtimeMs = Date.now()
    let bytes = item('p1:t')
    vi.mocked(libraryStore).mockReturnValue({
      available: () => true,
      list: async () => [{ fileName: 'Components/a.hew', size: bytes.length, mtimeMs }],
      read: async () => bytes,
      subscribe: () => () => {},
    } as unknown as LibraryStore)
    const calls: unknown[] = []
    const scene = {
      library_status_json: (library: object) => {
        if (Object.keys(library).length > 0) calls.push(library)
        return JSON.stringify({ links: [{ definition: '1', item: 'a', state: 'library_newer', copies: 1, locked: false, mine: 'p1:m', theirs: 'p1:t', name: 'Leg' }], itemPrints: {} })
      },
    } as unknown as WasmScene
    const options: UseLibraryLinksOptions = { scene, docRev: 0, docGeneration: 0, enabled: true, openedKey: 0, hasLinks: true }
    const { rerender } = renderHook((o: UseLibraryLinksOptions) => useLibraryLinks(o), { initialProps: options })
    await waitFor(() => expect(calls.at(-1)).toEqual({ a: { prints: { '7': 'p1:t' } } }))
    bytes = item('p1:u')
    const before = calls.length
    rerender({ ...options, openedKey: 1 })
    await waitFor(() => expect(calls.length).toBeGreaterThan(before))
    expect(calls.at(-1)).toEqual({ a: { prints: { '7': 'p1:u' } } })
  })
})
