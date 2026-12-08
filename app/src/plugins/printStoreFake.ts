/* oxlint-disable lingui/no-unlocalized-strings -- test support */
/**
 * Test support for the print store (M5-PLAN D29, work package W4-tests): a
 * fake host facade, set sources, page results and a one-pixel PNG. Imports
 * only types from the store, so it loads before the store exists.
 */
import { vi } from 'vitest'
import type { CallResult } from './hostCore'
import type { PrintHostChange, PrintHostFacade, PrintSetSource } from './printStore'

export const PLUGIN = 'com.example.labels'

export function setSource(over: Partial<PrintSetSource> = {}): PrintSetSource {
  return {
    plugin: PLUGIN,
    pluginName: 'Part Labels',
    id: 'sheet',
    label: 'Labels',
    area: 'drawing',
    count: 'sheet-count',
    page: 'sheet-page',
    state: 'running',
    options: [],
    ...over,
  }
}

export const keyOf = (s: Pick<PrintSetSource, 'plugin' | 'id'>): string => `${s.plugin}/${s.id}`

/** A valid `page` result: one black line. */
export const LINE_PAGE = { items: [{ kind: 'line', x1: 10, y1: 10, x2: 50, y2: 10, width: 0.3 }] }

/** A 1 x 1 RGBA PNG, base64 (what a plugin sends as `png`). */
export const PNG_1X1 = 'iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAYAAAAfFcSJAAAADUlEQVR42mNkYPhfDwAChwGA60e6kgAAAABJRU5ErkJggg=='

export interface Call {
  plugin: string
  command: string
  params: Record<string, unknown>
}

export type Handler = (call: Call) => CallResult<unknown> | Promise<CallResult<unknown>>

export interface Deferred<T> {
  promise: Promise<T>
  resolve(v: T): void
}
export function deferred<T>(): Deferred<T> {
  let resolve!: (v: T) => void
  const promise = new Promise<T>((r) => {
    resolve = r
  })
  return { promise, resolve }
}

export const ok = (value: unknown): CallResult<unknown> => ({ ok: true, value })
export const fail = (why: 'unavailable' | 'busy' | 'not_read_only' | 'failed'): CallResult<unknown> => ({ ok: false, why })

/** Answers `count` with `pages` and every `page` with a one-line page. */
export function standardHandler(pages: number, page: unknown = LINE_PAGE): Handler {
  return (c) => (c.command.endsWith('-count') ? ok({ pages }) : ok(page))
}

export interface FakeHost extends PrintHostFacade {
  /** Replace the answers. */
  handler: Handler
  calls: Call[]
  callCommand: ReturnType<typeof vi.fn> & PrintHostFacade['callCommand']
  hostConsole: ReturnType<typeof vi.fn> & PrintHostFacade['hostConsole']
  locale: ReturnType<typeof vi.fn> & PrintHostFacade['locale']
  decodePng: ReturnType<typeof vi.fn> & NonNullable<PrintHostFacade['decodePng']>
  /** Change the sets the host lists and tell the store (`'sets'`). */
  setSets(next: PrintSetSource[], change?: PrintHostChange): void
  emit(change: PrintHostChange): void
  /** The calls to one command, in order. */
  to(command: string): Call[]
  subscribers(): number
}

export function fakeHost(initial: PrintSetSource[], handler: Handler = standardHandler(2)): FakeHost {
  let sets = initial
  const subs = new Set<(c: PrintHostChange) => void>()
  const calls: Call[] = []
  const host = {
    handler,
    calls,
    sets: () => sets,
    callCommand: vi.fn(async (plugin: string, command: string, params: unknown) => {
      const call = { plugin, command, params: params as Record<string, unknown> }
      calls.push(call)
      return host.handler(call)
    }),
    hostConsole: vi.fn(),
    locale: vi.fn(() => 'en'),
    decodePng: vi.fn(async () => undefined),
    subscribe: (fn: (c: PrintHostChange) => void) => {
      subs.add(fn)
      return () => subs.delete(fn)
    },
    setSets(next: PrintSetSource[], change: PrintHostChange = 'sets') {
      sets = next
      for (const fn of [...subs]) fn(change)
    },
    emit(change: PrintHostChange) {
      for (const fn of [...subs]) fn(change)
    },
    to: (command: string) => calls.filter((c) => c.command === command),
    subscribers: () => subs.size,
  }
  return host as unknown as FakeHost
}

/** Lets every pending promise chain run (fake timers stay as they are). */
export async function flush(): Promise<void> {
  for (let i = 0; i < 4000; i++) await Promise.resolve()
  await vi.advanceTimersByTimeAsync(0)
}
