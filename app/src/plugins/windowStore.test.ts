// @vitest-environment jsdom
import { describe, expect, it, vi } from 'vitest'
import { createContributionStore } from './contributionStore'
import type { PluginWindowRow, SurfaceChannel, SurfaceInfo } from './hostCore'
import { hostToast } from './pluginToast'
import { createWindowStore, type WindowStoreDeps } from './windowStore'

const ID = 'com.example.windows'
const KEY = { plugin: ID, window: 'main' }
const INFO: SurfaceInfo = { ...KEY, title: 'Parts' }
const row = (over: Partial<PluginWindowRow> = {}): PluginWindowRow => ({
  ...KEY,
  pluginName: 'Wombat List',
  title: 'Parts',
  state: 'starting',
  blocked: null,
  ...over,
})

function kit(over: Partial<WindowStoreDeps> = {}, manifest: Record<string, unknown> = {}) {
  const contributions = createContributionStore()
  contributions.publish({
    names: new Map(),
    plugins: [
      {
        id: ID,
        state: 'activated',
        blocked: null,
        icons: new Map(),
        manifest: {
          id: ID,
          name: 'Wombat List',
          version: '1.0.0',
          icon: 'icon.svg',
          contributes: { windows: [{ id: 'main', title: 'Parts', html: 'main.html', min: [120, 80], default: [300, 200] }] },
          ...manifest,
        },
      },
    ],
  })
  const channel = {} as SurfaceChannel
  const deps = {
    contributions,
    readFile: vi.fn(async () => new TextEncoder().encode('<svg/>').buffer as ArrayBuffer),
    closeWindow: vi.fn(),
    restartPlugin: vi.fn(async () => {}),
    createFrame: vi.fn(async () => channel),
    locale: () => 'en',
    log: vi.fn(),
    ...over,
  }
  const store = createWindowStore(deps)
  const view = () => store.windows.snapshot().windows[0]
  return { store, deps, view, channel }
}

describe('the window store', () => {
  it('draws a row with the icon as a data URL and the manifest’s sizes', async () => {
    const { store, view, deps } = kit()
    store.layer.show([row()])
    expect(view()).toMatchObject({ ...KEY, min: [120, 80], defaultSize: [300, 200], state: { kind: 'starting' }, iconUrl: null })
    await vi.waitFor(() => expect(view().iconUrl).toBe(`data:image/svg+xml;base64,${btoa('<svg/>')}`))
    store.layer.show([row({ state: 'running' })])
    expect(deps.readFile).toHaveBeenCalledExactlyOnceWith(ID, 'icon.svg')
  })

  it('draws the generic icon for one that cannot be read or is too large', async () => {
    for (const readFile of [async () => Promise.reject(new Error('no')), async () => new ArrayBuffer(1 << 20)]) {
      const { store, view } = kit({ readFile })
      store.layer.show([row()])
      await new Promise((r) => setTimeout(r, 0))
      expect(view().iconUrl).toBeNull()
    }
  })

  it('moves the focus nonce only for the person’s own act; a plugin only raises', () => {
    const { store, view } = kit()
    store.layer.show([row()])
    expect(view().focusOnOpen).toBe(false)
    store.layer.focus(ID, 'main')
    store.layer.focus(ID, 'main')
    expect(view()).toMatchObject({ focusNonce: 0, raiseNonce: 2 })
    store.byUser(() => store.layer.focus(ID, 'main'))
    expect(view()).toMatchObject({ focusNonce: 1, raiseNonce: 2 })
    store.layer.show([])
    store.byUser(() => store.layer.show([row()]))
    expect(view().focusOnOpen).toBe(true)
    // The act is over with the call.
    store.layer.focus(ID, 'main')
    expect(view()).toMatchObject({ focusNonce: 0, raiseNonce: 1 })
  })

  it('turns window.set into one place request per call, with default resolved', () => {
    const { store, view } = kit()
    store.layer.show([row()])
    store.layer.set(ID, 'main', { title: 'Other' })
    expect(view().placeRequest).toBeNull()
    store.layer.set(ID, 'main', { size: [400, 250], position: [10, 20] })
    const first = view().placeRequest!
    expect(first).toEqual({ nonce: first.nonce, size: { width: 400, height: 250 }, position: { x: 10, y: 20 } })
    store.layer.set(ID, 'main', { size: 'default' })
    expect(view().placeRequest).toEqual({ nonce: expect.any(Number), size: { width: 300, height: 200 } })
    expect(view().placeRequest!.nonce).not.toBe(first.nonce)
    store.layer.set(ID, 'main', { position: 'center' })
    expect(view().placeRequest).toEqual({ nonce: expect.any(Number), position: 'center' })
  })

  it('reloads once however often asked, and says so while it runs', async () => {
    let finish!: () => void
    const { store, view, deps } = kit({ restartPlugin: vi.fn(() => new Promise<void>((r) => (finish = r))) })
    store.layer.show([row({ state: 'stopped' })])
    const { onReload } = store.windows.snapshot()
    onReload(ID)
    onReload(ID)
    expect(deps.restartPlugin).toHaveBeenCalledTimes(1)
    expect(view().state).toEqual({ kind: 'stopped', reloading: true })
    finish()
    await vi.waitFor(() => expect(view().state).toEqual({ kind: 'stopped', reloading: false }))
  })

  it('makes the frame once its element is there, passing over a mount that is taken back', async () => {
    const { store, deps, channel } = kit()
    store.layer.show([row()])
    const opened = store.openSurface(INFO, () => {})
    const { onFrameMount } = store.windows.snapshot()
    const node = document.createElement('div')
    onFrameMount(ID, 'main', node)
    onFrameMount(ID, 'main', null)
    onFrameMount(ID, 'main', node)
    await expect(opened).resolves.toBe(channel)
    expect(deps.createFrame).toHaveBeenCalledExactlyOnceWith(node, INFO, expect.any(Function))
  })

  it.each([
    ['the window closes', (s: ReturnType<typeof kit>['store']) => s.layer.show([]), /closed/],
    ['the host stops', (s: ReturnType<typeof kit>['store']) => s.dispose(), /stopped/],
    ['nothing draws it in time', () => {}, /not drawn/],
  ])('gives up waiting for the element when %s', async (_name, end, why) => {
    const { store, deps } = kit({ mountTimeoutMs: 20 })
    store.layer.show([row()])
    const opened = store.openSurface(INFO, () => {})
    end(store)
    await expect(opened).rejects.toThrow(why)
    expect(deps.createFrame).not.toHaveBeenCalled()
  })
})

describe('a toast the host asks for', () => {
  it('puts the plugin’s name on its words and runs its action once', () => {
    expect(hostToast('Saved', { from: 'Wombat List', kind: 'error' })).toEqual(['Wombat List: Saved', { isError: true, actions: undefined }])
    const run = vi.fn()
    const [message, look] = hostToast('Wombat List stopped working.', { kind: 'error', action: { label: 'Reload', run } })
    expect(message).toBe('Wombat List stopped working.')
    look.actions![0].run()
    look.actions![0].run()
    expect(run).toHaveBeenCalledTimes(1)
  })
})
