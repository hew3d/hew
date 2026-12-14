/* oxlint-disable lingui/no-unlocalized-strings -- test fixtures */
/**
 * How the desktop Library window learns which side to show
 * (LIBRARY-PLUGINS-SIDE.md D12): `#library/plugins` for a new window, the
 * `library-show-side` event for one that exists. It passes a side request to
 * `LibraryDialog`, which applies the gate.
 */
import { act, cleanup, render } from '@testing-library/react'
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest'

interface Request {
  side: 'library' | 'plugins'
  seq: number
}

const seam = vi.hoisted(() => ({
  listeners: new Map<string, Set<(e: { payload: unknown }) => void>>(),
  props: null as null | { sideRequest?: unknown },
}))

const listen = vi.hoisted(() => async (name: string, cb: (e: { payload: unknown }) => void) => {
  const set = seam.listeners.get(name) ?? new Set()
  seam.listeners.set(name, set.add(cb))
  return () => {
    set.delete(cb)
  }
})

vi.mock('@tauri-apps/api/core', () => ({ invoke: vi.fn(async () => true) }))
vi.mock('@tauri-apps/api/event', () => ({ emit: vi.fn(), listen }))
vi.mock('@tauri-apps/api/window', () => ({ getCurrentWindow: () => ({ close: vi.fn(), listen }) }))
vi.mock('@tauri-apps/api/webviewWindow', () => ({ getCurrentWebviewWindow: () => ({ listen }) }))
vi.mock('../clipboard/useTextFieldMenuActions', () => ({ useTextFieldMenuActions: () => {} }))
vi.mock('../library/sourcesDeps', () => ({ defaultSourcesBinding: () => undefined }))
vi.mock('./LibraryDialog', () => ({
  LibraryDialog: (props: { sideRequest?: unknown }) => {
    seam.props = props
    return null
  },
}))

import { LibraryWindow } from './LibraryWindow'

const request = () => seam.props!.sideRequest as Request | undefined
const side = () => request()?.side ?? 'library'
async function mount(hash: string) {
  window.location.hash = hash
  const view = render(<LibraryWindow />)
  await act(async () => {})
  return view
}
async function emitSide(to: 'library' | 'plugins') {
  await act(async () => {
    for (const cb of seam.listeners.get('library-show-side') ?? []) cb({ payload: { side: to } })
  })
}

beforeEach(() => {
  seam.listeners.clear()
  seam.props = null
})
afterEach(() => {
  cleanup()
  window.location.hash = ''
})

describe('LibraryWindow side', () => {
  it('asks for Library from the plain hash', async () => {
    await mount('#library')
    expect(side()).toBe('library')
  })

  it('asks for Plugins from #library/plugins', async () => {
    await mount('#library/plugins')
    expect(side()).toBe('plugins')
  })

  it('switches on library-show-side, with a new request each time', async () => {
    await mount('#library')
    await emitSide('plugins')
    expect(side()).toBe('plugins')
    const first = request()!.seq
    await emitSide('plugins')
    expect(side()).toBe('plugins')
    expect(request()!.seq).not.toBe(first)
  })

  it('a later event makes a new request after the cold one', async () => {
    await mount('#library/plugins')
    const cold = request()!.seq
    await emitSide('plugins')
    expect(request()!.seq).not.toBe(cold)
  })

  it('stops listening when it goes away', async () => {
    const view = await mount('#library')
    expect(seam.listeners.get('library-show-side')?.size).toBe(1)
    view.unmount()
    await act(async () => {})
    expect(seam.listeners.get('library-show-side')?.size).toBe(0)
  })
})
