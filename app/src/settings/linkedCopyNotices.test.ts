// @vitest-environment jsdom
import { describe, expect, it, beforeEach, afterEach, vi } from 'vitest'

const KEY = 'hew.settings.linkedCopyNotices'
const ZERO = { on: true, rename: 0, paint: 0, shape: 0 }

/** A fresh module over whatever localStorage holds now, as a new window. */
async function load() {
  vi.resetModules()
  return import('./linkedCopyNotices')
}
const stored = (): unknown => JSON.parse(localStorage.getItem(KEY)!)

beforeEach(() => localStorage.clear())

describe('linked-copy notices setting', () => {
  it('defaults to on with no counts, also over unreadable storage', async () => {
    expect((await load()).getLinkedCopyNotices()).toEqual(ZERO)
    for (const bad of ['garbage', 'null', '5', '{"on":"yes"}']) {
      localStorage.setItem(KEY, bad)
      expect((await load()).getLinkedCopyNotices()).toEqual(ZERO)
    }
  })

  it('counts each kind to three, then refuses, and remembers it', async () => {
    const s = await load()
    expect([1, 2, 3, 4].map(() => s.takeLinkedCopyNotice('paint'))).toEqual([true, true, true, false])
    expect(s.takeLinkedCopyNotice('rename')).toBe(true)
    expect(stored()).toEqual({ ...ZERO, paint: 3, rename: 1 })
    const again = await load()
    expect(again.takeLinkedCopyNotice('paint')).toBe(false)
    expect(again.takeLinkedCopyNotice('shape')).toBe(true)
  })

  it('switched off it neither shows nor counts', async () => {
    const s = await load()
    s.setLinkedCopyNoticesOn(false)
    expect(s.takeLinkedCopyNotice('shape')).toBe(false)
    expect(s.getLinkedCopyNotices()).toEqual({ ...ZERO, on: false })
  })

  it('turning the switch on from off resets the counts, and only then', async () => {
    const s = await load()
    s.takeLinkedCopyNotice('rename')
    s.setLinkedCopyNoticesOn(true)
    expect(s.getLinkedCopyNotices().rename).toBe(1)
    s.setLinkedCopyNoticesOn(false)
    expect(s.getLinkedCopyNotices().rename).toBe(1)
    s.setLinkedCopyNoticesOn(true)
    expect(s.getLinkedCopyNotices()).toEqual(ZERO)
    expect(stored()).toEqual(ZERO)
  })

  it('notifies subscribers and follows another tab through the storage event', async () => {
    const s = await load()
    const cb = vi.fn()
    const off = s.subscribeLinkedCopyNotices(cb)
    s.takeLinkedCopyNotice('paint')
    expect(cb).toHaveBeenLastCalledWith({ ...ZERO, paint: 1 })
    window.dispatchEvent(new StorageEvent('storage', { key: KEY, newValue: JSON.stringify({ ...ZERO, on: false }) }))
    expect(cb).toHaveBeenLastCalledWith({ ...ZERO, on: false })
    expect(s.takeLinkedCopyNotice('paint')).toBe(false)
    off()
  })

  it('keeps one snapshot until the value changes', async () => {
    const s = await load()
    expect(s.getLinkedCopyNotices()).toBe(s.getLinkedCopyNotices())
  })
})

describe('settings-changed from another window (desktop shell)', () => {
  afterEach(() => {
    // @ts-expect-error — jsdom has no such property unless a test set it.
    delete window.__TAURI_INTERNALS__
  })

  it('takes the other window value and ignores what it cannot read', async () => {
    const callbacks: ((e: { payload: unknown }) => void)[] = []
    Object.defineProperty(window, '__TAURI_INTERNALS__', {
      value: {
        transformCallback: (cb: (e: { payload: unknown }) => void) => callbacks.push(cb),
        invoke: async () => 0,
        unregisterCallback: () => {},
      },
      configurable: true,
    })
    const s = await load()
    await vi.waitFor(() => expect(callbacks.length).toBeGreaterThanOrEqual(1))
    const send = (payload: unknown): void => callbacks.forEach((h) => h({ payload }))
    send({ linkedCopyNotices: { on: false, rename: 2, paint: 0, shape: 1 } })
    expect(s.getLinkedCopyNotices()).toEqual({ on: false, rename: 2, paint: 0, shape: 1 })
    send({ theme: 'dark' })
    send({ linkedCopyNotices: 'garbage' })
    expect(s.getLinkedCopyNotices().rename).toBe(2)
  })
})
