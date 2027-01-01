/**
 * The Mac window asks the shell to size it (M23) and scrolls only when it must
 * (M24). jsdom lays nothing out, so heights are stubbed: the tab strip's by
 * `layout.strip`, every other element's by `layout.body`, and
 * `ResizeObserver` is driven by hand.
 */
import { act, fireEvent, render, screen, waitFor } from '@testing-library/react'
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest'
import { SettingsWindow } from './SettingsWindow'

interface Fit {
  contentHeight: number
  animate: boolean
  sequence: number
}

const seam = vi.hoisted(() => ({
  updater: (): Promise<boolean> => Promise.resolve(false),
  fit: (): Promise<unknown> => Promise.resolve({ height: 520, capped: false }),
  invoke: vi.fn(async (_cmd: string, _args?: unknown): Promise<unknown> => undefined),
}))
vi.mock('../io/fileHost', async (original) => ({
  ...(await original<typeof import('../io/fileHost')>()),
  isTauri: true,
}))
vi.mock('../platform', async (original) => ({
  ...(await original<typeof import('../platform')>()),
  isMac: true,
}))
vi.mock('../updater/updateIpc', async (original) => ({
  ...(await original<typeof import('../updater/updateIpc')>()),
  updaterAvailable: () => seam.updater(),
  updateAutoGet: () => Promise.resolve({ supported: true, enabled: true }),
}))
vi.mock('@tauri-apps/api/core', async (original) => ({
  ...(await original<typeof import('@tauri-apps/api/core')>()),
  invoke: seam.invoke,
}))
vi.mock('@tauri-apps/api/event', () => ({ listen: async () => () => {}, emit: async () => {} }))
vi.mock('@tauri-apps/api/webviewWindow', () => ({
  getCurrentWebviewWindow: () => ({ listen: async () => () => {} }),
}))

/** Holds the lazy Plugins page back until a test lets it through. */
const plugins = vi.hoisted(() => {
  let open!: () => void
  const gate = new Promise<void>((resolve) => (open = resolve))
  const listeners = new Set<() => void>()
  const list = {
    loading: false,
    set(loading: boolean) {
      list.loading = loading
      listeners.forEach((l) => l())
    },
    subscribe(l: () => void) {
      listeners.add(l)
      return () => void listeners.delete(l)
    },
  }
  return { gate, open: () => open(), list }
})
vi.mock('../plugins/PluginsSettingsPage', async () => {
  const { useSyncExternalStore } = await import('react')
  await plugins.gate
  return {
    PluginsSettingsPage: () => {
      const loading = useSyncExternalStore(plugins.list.subscribe, () => plugins.list.loading)
      return <div data-testid="plugins-page" data-settings-loading={loading ? '' : undefined} />
    },
  }
})

const layout = { strip: 60, body: 400 }
const observers = new Set<StubObserver>()

class StubObserver {
  private targets = new Set<Element>()
  private callback: ResizeObserverCallback
  constructor(callback: ResizeObserverCallback) {
    this.callback = callback
    observers.add(this)
  }
  observe(el: Element): void {
    this.targets.add(el)
    // As the real one does: a first report for each new target.
    queueMicrotask(() => this.report([el]))
  }
  unobserve(el: Element): void {
    this.targets.delete(el)
  }
  disconnect(): void {
    this.targets.clear()
  }
  report(only?: Element[]): void {
    const entries = [...this.targets]
      .filter((el) => el.isConnected && (only === undefined || only.includes(el)))
      .map((target) => {
        const height = (target as HTMLElement).offsetHeight
        const box = [{ blockSize: height, inlineSize: 760 }]
        return { target, contentRect: { height, width: 760 }, borderBoxSize: box, contentBoxSize: box } as unknown as ResizeObserverEntry
      })
    if (entries.length > 0) this.callback(entries, this as unknown as ResizeObserver)
  }
}

const heightOf = (el: Element): number => (el.getAttribute('role') === 'tablist' ? layout.strip : layout.body)
const PROPS = ['offsetHeight', 'scrollHeight'] as const
const saved = PROPS.map((p) => Object.getOwnPropertyDescriptor(p === 'offsetHeight' ? HTMLElement.prototype : Element.prototype, p))
const rect = Element.prototype.getBoundingClientRect

const reduceMotion = (matches: boolean) =>
  vi.stubGlobal('matchMedia', (query: string) => ({
    matches: matches && query.includes('reduced-motion'),
    media: query,
    addEventListener: () => {},
    removeEventListener: () => {},
    addListener: () => {},
    removeListener: () => {},
  }))

beforeEach(() => {
  plugins.list.set(false)
  localStorage.clear()
  observers.clear()
  layout.strip = 60
  layout.body = 400
  seam.updater = () => Promise.resolve(false)
  seam.fit = () => Promise.resolve({ height: 520, capped: false })
  seam.invoke.mockReset()
  seam.invoke.mockImplementation(async (cmd: string) => (cmd === 'fit_settings_window' ? seam.fit() : undefined))
  vi.stubGlobal('ResizeObserver', StubObserver)
  // A hidden window never gets an animation frame: nothing may wait for one.
  vi.stubGlobal('requestAnimationFrame', () => 0)
  reduceMotion(false)
  for (const p of PROPS) {
    Object.defineProperty(HTMLElement.prototype, p, {
      configurable: true,
      get(this: Element) {
        return heightOf(this)
      },
    })
  }
  Element.prototype.getBoundingClientRect = function (this: Element) {
    const height = heightOf(this)
    return { x: 0, y: 0, top: 0, left: 0, right: 760, bottom: height, width: 760, height, toJSON: () => ({}) } as DOMRect
  }
})
afterEach(() => {
  vi.unstubAllGlobals()
  PROPS.forEach((p, i) => {
    delete (HTMLElement.prototype as unknown as Record<string, unknown>)[p]
    const was = saved[i]
    if (was !== undefined) Object.defineProperty(p === 'offsetHeight' ? HTMLElement.prototype : Element.prototype, p, was)
  })
  Element.prototype.getBoundingClientRect = rect
})

const fits = (): Fit[] => seam.invoke.mock.calls.filter(([cmd]) => cmd === 'fit_settings_window').map(([, args]) => args as Fit)
const settle = () => act(async () => new Promise((r) => setTimeout(r, 20)))
/** Every observer reports its targets again, as after a layout. */
const relayout = async () => {
  act(() => observers.forEach((o) => o.report()))
  await settle()
}
const overflow = () => {
  const style = screen.getByRole('tabpanel').style
  return style.overflowY || style.overflow
}
/** The strip and the content, plus at most the pane's own padding and border. */
const expectSum = (fit: Fit) => {
  expect(fit.contentHeight).toBeGreaterThanOrEqual(layout.strip + layout.body)
  expect(fit.contentHeight).toBeLessThanOrEqual(layout.strip + layout.body + 44)
}
async function shown() {
  render(<SettingsWindow />)
  await waitFor(() => expect(fits()).toHaveLength(1))
  await settle()
}

describe('asking for a fit (M23)', () => {
  it('sends the tab strip’s height plus the pane’s, once', async () => {
    await shown()
    expect(fits()).toHaveLength(1)
    expectSum(fits()[0])
  })

  it('waits for the first tab’s settings, so the Updates section is counted', async () => {
    let answer!: (available: boolean) => void
    const asked = new Promise<boolean>((resolve) => (answer = resolve))
    seam.updater = () => asked
    render(<SettingsWindow />)
    await settle()
    await relayout()
    expect(fits()).toHaveLength(0)
    await act(async () => answer(true))
    await waitFor(() => expect(fits()).toHaveLength(1))
    expect(document.getElementById('settings-auto-update')).not.toBeNull()
  })

  it('sends again only when the sum changes, for content and for the tab strip', async () => {
    await shown()
    const first = fits()[0].contentHeight
    await relayout()
    expect(fits()).toHaveLength(1)
    layout.body = 700
    await relayout()
    expect(fits()).toHaveLength(2)
    expect(fits()[1].contentHeight).toBe(first + 300)
    layout.strip = 75
    await relayout()
    expect(fits()).toHaveLength(3)
    expect(fits()[2].contentHeight).toBe(first + 315)
  })

  it('holds the height while a pane is still loading', async () => {
    await shown()
    layout.body = 0
    fireEvent.click(screen.getByRole('tab', { name: 'Plugins' }))
    await settle()
    await relayout()
    expect(fits()).toHaveLength(1)
    layout.body = 388
    await act(async () => plugins.open())
    await screen.findByTestId('plugins-page')
    await relayout()
    expect(fits()).toHaveLength(2)
    expectSum(fits()[1])
  })

  it('fits when loading ends even though no size changes', async () => {
    await shown()
    plugins.open()
    plugins.list.set(true)
    layout.body = 100
    fireEvent.click(screen.getByRole('tab', { name: 'Plugins' }))
    await screen.findByTestId('plugins-page')
    await settle()
    expect(fits()).toHaveLength(1)
    // The loaded page is as tall as "Loading…": the observer has nothing to say.
    await act(async () => plugins.list.set(false))
    await settle()
    expect(fits()).toHaveLength(2)
    expectSum(fits()[1])
  })

  it('follows a tab change and a category opening', async () => {
    await shown()
    layout.body = 250
    fireEvent.click(screen.getByRole('tab', { name: 'Keyboard shortcuts' }))
    await settle()
    expect(fits()).toHaveLength(2)
    expectSum(fits()[1])
    layout.body = 900
    fireEvent.click(document.querySelector('[data-settings-category="draw"]')!)
    await settle()
    expect(fits()).toHaveLength(3)
    expectSum(fits()[2])
  })

  it('numbers each fit so that the numbers only grow, even across a reopened window', async () => {
    const now = vi.spyOn(Date, 'now').mockReturnValue(1_000)
    try {
      const firstWindow = render(<SettingsWindow />)
      await waitFor(() => expect(fits()).toHaveLength(1))
      await settle()
      // Same millisecond: the number still grows.
      layout.body = 700
      await relayout()
      expect(fits()).toHaveLength(2)
      expect(fits()[1].sequence).toBeGreaterThan(fits()[0].sequence)
      const lastOfFirst = fits()[1].sequence
      firstWindow.unmount()

      now.mockReturnValue(5_000)
      seam.invoke.mockClear()
      render(<SettingsWindow />)
      await waitFor(() => expect(fits()).toHaveLength(1))
      expect(fits()[0].sequence).toBeGreaterThan(lastOfFirst)
    } finally {
      now.mockRestore()
    }
  })

  it.each([
    [false, true],
    [true, false],
  ])('with Reduce Motion %s asks to animate: %s', async (reduce, animate) => {
    reduceMotion(reduce)
    await shown()
    expect(fits()[0].animate).toBe(animate)
  })
})

describe('the pane scrolls only when it must (M24)', () => {
  it('is not hidden before the first fit has answered', async () => {
    seam.fit = () => new Promise(() => {})
    await shown()
    expect(overflow()).not.toBe('hidden')
  })

  it('is hidden after a fit that was not capped, and scrolls after a capped one', async () => {
    await shown()
    await waitFor(() => expect(overflow()).toBe('hidden'))
    seam.fit = () => Promise.resolve({ height: 600, capped: true })
    layout.body = 2000
    await relayout()
    expect(['', 'auto']).toContain(overflow())
    seam.fit = () => Promise.resolve({ height: 520, capped: false })
    layout.body = 300
    await relayout()
    expect(overflow()).toBe('hidden')
  })

  it('scrolls again when a fit call fails', async () => {
    await shown()
    await waitFor(() => expect(overflow()).toBe('hidden'))
    seam.fit = () => Promise.reject('no window')
    layout.body = 2000
    await relayout()
    expect(['', 'auto']).toContain(overflow())
  })
})
