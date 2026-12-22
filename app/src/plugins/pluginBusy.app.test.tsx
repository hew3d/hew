/**
 * App hands the busy reason to the plugin view
 * (docs/design/lost-actions.md D15). App is mounted over the real kernel with
 * a stand-in plugin host that publishes one item to a menu, a plugin menu, a
 * toolbar, the dock and the palette; a harness compound then holds the
 * document.
 */
import { readFile } from 'node:fs/promises'
import { dirname, resolve } from 'node:path'
import { fileURLToPath } from 'node:url'
import { act, fireEvent, render, screen, waitFor, within } from '@testing-library/react'
import { afterAll, afterEach, beforeAll, beforeEach, describe, expect, it, vi } from 'vitest'
import init, { Scene, version } from '../wasm/pkg/wasm_api.js'
import { getBusy, getBusyPulse } from '../api/busyState'
import type { ActionOutcome } from '../preview/pluginUiTypes'
import { setShowWelcome } from '../settings/welcomeScreen'
import { requiresPreview } from '../test/requiresPreview'

const REASON = 'Waiting for Hold to finish'
const runAction = vi.hoisted(() => {
  // The Plugins switch is read once, as the app's modules load.
  localStorage.setItem('hew.settings.preview', JSON.stringify({ off: [], on: ['plugins'] }))
  return vi.fn(async (): Promise<ActionOutcome> => 'ran')
})

vi.mock('../preview/loaderRoots', async (importOriginal) => {
  const actual = await importOriginal<typeof import('../preview/loaderRoots')>()
  const { createContributionStore } = await import('./contributionStore')
  const { createPluginUi } = await import('./pluginUi')
  const id = 'com.example.parts'
  return {
    ...actual,
    loadPluginHost: async () => (start: Parameters<Awaited<ReturnType<NonNullable<typeof actual.loadPluginHost>>>>[0]) => {
      const store = createContributionStore()
      store.publish({
        names: new Map([[id, 'Parts']]),
        plugins: [
          {
            id,
            state: 'enabled',
            blocked: null,
            icons: new Map(),
            manifest: {
              id,
              name: 'Parts',
              version: '1.0.0',
              contributes: {
                actions: [{ id: 'mark', label: 'Zzqx mark', command: 'mark' }],
                menus: { edit: ['mark'], plugin: ['mark'], dock: ['mark'] },
                toolbars: [{ id: 'main', label: 'Parts bar', items: ['mark'] }],
              },
            },
          },
        ],
      })
      start.onPluginUi?.(createPluginUi({ store, host: { runAction } }))
      return () => {}
    },
  }
})

vi.mock('../wasm/loader', () => ({
  loadKernel: async () => ({ version, demo_mesh: vi.fn(), newScene: () => new Scene() }),
}))

// jsdom has no WebGL: every renderer method does nothing.
vi.mock('three', async (importOriginal) => {
  const actual = await importOriginal<typeof import('three')>()
  class StubRenderer {
    constructor() {
      const own: Record<string | symbol, unknown> = {
        domElement: document.createElement('canvas'),
        shadowMap: {},
        info: { render: {}, memory: {} },
        capabilities: { getMaxAnisotropy: () => 1, maxTextureSize: 4096 },
        getSize: (v: { set(x: number, y: number): unknown }) => v.set(800, 600),
        getDrawingBufferSize: (v: { set(x: number, y: number): unknown }) => v.set(800, 600),
        getPixelRatio: () => 1,
        getContext: () => null,
        getClearColor: (c: unknown) => c,
        getClearAlpha: () => 1,
        getRenderTarget: () => null,
      }
      return new Proxy(own, {
        get: (t, key) => {
          if (!(key in t) && key !== 'then') t[key] = () => {}
          return t[key]
        },
      })
    }
  }
  return { ...actual, WebGLRenderer: StubRenderer }
})

import App from '../App'

beforeAll(async () => {
  const here = dirname(fileURLToPath(import.meta.url))
  const bytes = await readFile(resolve(here, '../wasm/pkg/wasm_api_bg.wasm'))
  await init({ module_or_path: bytes })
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

beforeEach((ctx) => {
  requiresPreview(ctx, 'plugins')
  setShowWelcome(false)
  runAction.mockClear()
})

afterEach(() => {
  act(() => getBusy()?.cancel())
})

afterAll(() => vi.unstubAllGlobals())

async function mounted() {
  render(<App />)
  await waitFor(() => expect(window.__hew_test?.isReady()).toBe(true), { timeout: 15_000 })
  await screen.findByRole('button', { name: 'Zzqx mark' }, { timeout: 5_000 })
}

const hold = () => act(() => void window.__hew_test!.beginCompound('Hold'))
const release = () => act(() => getBusy()?.cancel())

const railButton = () => within(screen.getByRole('complementary', { name: 'Tool rail' })).getByRole('button', { name: 'Zzqx mark' }) as HTMLButtonElement
const dockButton = () => document.querySelector(`[data-dock-verb="plugin:com.example.parts:mark"]`) as HTMLButtonElement
const menuRow = (menu: string) => {
  const trigger = screen.getByRole('button', { name: menu })
  const wrapper = trigger.parentElement as HTMLElement
  if (wrapper.querySelector(':scope > div') === null) fireEvent.click(trigger)
  return within(wrapper).getByText('Zzqx mark').closest('[title], [style*="cursor"]') as HTMLElement
}

describe('plugin items in App while the document is held (D15)', () => {
  it('disables the rail and dock items with the reason, and restores them', async () => {
    await mounted()
    expect(railButton()).toBeEnabled()
    hold()
    for (const button of [railButton(), dockButton()]) {
      expect(button).toBeDisabled()
      expect(button.title).toContain(REASON)
    }
    release()
    expect(railButton()).toBeEnabled()
    expect(dockButton()).toBeEnabled()
  })

  it.each(['Edit', 'Parts'])('disables the row in the %s menu while it is open', async (menu) => {
    await mounted()
    const row = menuRow(menu)
    hold()
    expect(row).toHaveAttribute('title', REASON)
    fireEvent.mouseDown(row)
    expect(runAction).not.toHaveBeenCalled()
    release()
    expect(menuRow(menu)).not.toHaveAttribute('title', REASON)
  })

  it('lists the palette entry greyed with the reason', async () => {
    await mounted()
    hold()
    fireEvent.click(screen.getByRole('button', { name: 'Search tools, actions, help' }))
    fireEvent.change(screen.getByRole('textbox', { name: 'Search' }), { target: { value: 'Zzqx' } })
    const option = screen.getByRole('option')
    expect(option).toHaveAttribute('aria-disabled', 'true')
    expect(option).toHaveTextContent(REASON)
  })

  // D24: the host can find the document held where the window did not (a
  // caller waiting for it, a file being read).
  it('shows the busy notice when the host answers that the document is busy', async () => {
    await mounted()
    const before = getBusyPulse()
    runAction.mockResolvedValueOnce('busy')
    await act(async () => void fireEvent.click(railButton()))
    expect(runAction).toHaveBeenCalledTimes(1)
    await waitFor(() => expect(getBusyPulse()).toBeGreaterThan(before))
  })

  // A hold the busy store knows nothing of has no notice to pulse, and a
  // click answered with nothing on screen is a silent no-op.
  it('puts up the notice with its generic text when the busy store has nothing to show', async () => {
    await mounted()
    expect(getBusy()).toBeNull()
    expect(screen.queryByTestId('busy-notice')).toBeNull()
    runAction.mockResolvedValueOnce('busy')
    await act(async () => void fireEvent.click(railButton()))
    expect(await screen.findByTestId('busy-notice')).toHaveTextContent('A plugin is working…')
  })

  it('does not for an action that ran or waits for its plugin to start', async () => {
    await mounted()
    const before = getBusyPulse()
    runAction.mockResolvedValueOnce('starting')
    await act(async () => void fireEvent.click(railButton()))
    await act(async () => void fireEvent.click(railButton()))
    expect(runAction).toHaveBeenCalledTimes(2)
    expect(getBusyPulse()).toBe(before)
  })
})
