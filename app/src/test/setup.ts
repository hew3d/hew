/**
 * Vitest setup for the component-test harness. Loaded via `setupFiles`, so
 * it runs for **every** suite — node (`.test.ts`) and jsdom (`.test.tsx`) alike —
 * and must be a no-op for the node ones.
 *
 * It does five things:
 *  1. Registers `@testing-library/jest-dom`'s matchers (`toBeInTheDocument`, …).
 *  2. Provides an in-memory `localStorage`/`sessionStorage`. Neither Node 26 nor
 *     jsdom 25 exposes Web Storage by default, so components that persist settings
 *     would otherwise hit `undefined`. This centralizes the `FakeStorage` pattern
 *     the pure-logic suites each rolled by hand (e.g. settings/debugMode.test.ts);
 *     those still install + restore their own stub, which now restores to this
 *     shared one instead of `undefined`.
 *  3. Auto-unmounts React trees after each test (jsdom only) so component suites
 *     don't leak DOM into one another.
 *  4. Activates the English message catalog and wraps each `render` in it.
 *  5. When a file ends (jsdom only), lets React finish the work it has queued
 *     and drops the timers still pending, as a browser does when a page closes.
 */
import '@testing-library/jest-dom/vitest'
import { afterAll, afterEach, vi } from 'vitest'
import type { RenderOptions } from '@testing-library/react'
import { i18n } from '@lingui/core'
import { messages as englishMessages } from '../locales/en/messages.po'

// 4. Localization: activate the real English catalog for every suite (so
//    `t`/`msg` resolve exactly as in the app, and `Intl` formatting has a
//    locale), and wrap every Testing Library `render` in an I18nProvider
//    (docs/LOCALIZATION.md) so components using `useLingui()`/`<Trans>`
//    render without each test mounting a provider. A test's own `wrapper`
//    option nests inside it.
i18n.load('en', englishMessages)
i18n.activate('en')

vi.mock('@testing-library/react', async (importOriginal) => {
  const actual = await importOriginal<typeof import('@testing-library/react')>()
  const { createElement } = await import('react')
  const { I18nTestProvider } = await import('./i18nTestProvider')
  type RenderFn = typeof actual.render
  const render = ((ui: React.ReactNode, options?: RenderOptions) => {
    const Inner = options?.wrapper
    const wrapper: React.ComponentType<{ children: React.ReactNode }> = ({ children }) =>
      createElement(I18nTestProvider, null, Inner ? createElement(Inner, null, children) : children)
    return actual.render(ui, { ...options, wrapper })
  }) as RenderFn
  return { ...actual, render }
})

class MemoryStorage implements Storage {
  private store = new Map<string, string>()
  get length(): number {
    return this.store.size
  }
  clear(): void {
    this.store.clear()
  }
  getItem(key: string): string | null {
    return this.store.has(key) ? this.store.get(key)! : null
  }
  key(index: number): string | null {
    return [...this.store.keys()][index] ?? null
  }
  removeItem(key: string): void {
    this.store.delete(key)
  }
  setItem(key: string, value: string): void {
    this.store.set(key, String(value))
  }
}

const g = globalThis as { localStorage?: Storage; sessionStorage?: Storage }
if (g.localStorage === undefined) g.localStorage = new MemoryStorage()
if (g.sessionStorage === undefined) g.sessionStorage = new MemoryStorage()

// React unmount only applies where there's a DOM; importing @testing-library/react
// is deferred so the node suites never load react-dom.
afterEach(async () => {
  if (typeof document !== 'undefined') {
    const { cleanup } = await import('@testing-library/react')
    cleanup()
  }
})

// waitFor/findBy default to 1 s, which a loaded machine (a full verify run
// next to a cargo build) overruns on tests that pass alone. Give them room.
if (typeof document !== 'undefined') {
  const { configure } = await import('@testing-library/react')
  configure({ asyncUtilTimeout: 5000 })
}

// 5. The app's timers are Node's here, and outlive the jsdom window: one that
//    comes due after the environment is torn down finds no `window` or
//    `document`, and its error fails a run whose tests all passed. That
//    depends on how slow the machine is, so every pending timer goes with the
//    file. React's scheduler queues with `setImmediate`, which the unmounts
//    above still do: that work runs out first. Fake timers install over these
//    and restore them.
if (typeof document !== 'undefined') {
  type Callback = (...args: unknown[]) => void
  const { setTimeout: startTimeout, setInterval: startInterval, clearTimeout: stop } = globalThis
  // Node's, which the app's types (a browser's) do not declare.
  const { setImmediate: nextTurn } = globalThis as unknown as { setImmediate: (done: () => void) => void }
  const pending = new Set<ReturnType<typeof setTimeout>>()
  globalThis.setTimeout = Object.assign((fn: Callback, ms?: number, ...args: unknown[]) => {
    const timer = startTimeout(() => {
      pending.delete(timer)
      fn(...args)
    }, ms)
    pending.add(timer)
    return timer
  }, startTimeout)
  globalThis.setInterval = Object.assign((fn: Callback, ms?: number, ...args: unknown[]) => {
    const timer = startInterval(fn, ms, ...args)
    pending.add(timer)
    return timer
  }, startInterval)
  afterAll(async () => {
    // One piece of React's work can queue the next.
    for (let turn = 0; turn < 3; turn++) await new Promise<void>((done) => nextTurn(done))
    // A Node timer handle clears either kind.
    for (const timer of pending) stop(timer)
    pending.clear()
  })
}
