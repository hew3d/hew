/**
 * Plugin windows from the SDK's side: the direct port between a window's page
 * and the plugin's background (`hew.surfaces` there, `hew.background` in the
 * page), and the `units` and `theme` messages as both realms keep them. The
 * oracle is the surface wire contract; "C29" and the like name its numbered
 * cases.
 *
 * The two runtimes are wired to the two ends of a real `MessageChannel`, so
 * structured cloning and buffer transfer are the platform's own.
 *
 * The interfaces below are what `sdk/plugin/src/surfaceRuntime.ts`
 * (`createSurfaceRuntime`) and `core.ts` (`receive(message, ports)`,
 * `hew.surfaces`, `hew.units`, `hew.onThemeChange`) are expected to give.
 */

import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest'
import { requiresPreview } from '../test/requiresPreview'
import { createRuntime, HewRefusal, type Runtime } from '../../../sdk/plugin/src/core'
import { createSurfaceRuntime } from '../../../sdk/plugin/src/surfaceRuntime'
import type { HostToRealm, RealmToHost } from '../../../sdk/plugin/src/protocol'

// ------------------------------------------------- the interfaces under test

interface Ctx {
  window: string
  surface: number
  signal: AbortSignal
}
interface Units {
  state(): { format: string; precision: unknown; locale: string }
  onChange(fn: () => void): () => void
}
interface BackgroundHew {
  ready: Promise<void>
  theme: 'light' | 'dark' | null
  onThemeChange(fn: (theme: 'light' | 'dark') => void): () => void
  units: Units
  surfaces: {
    handle(name: string, fn: (params: any, ctx: Ctx) => unknown): void
    post(window: string, event: string, data?: unknown, transfer?: ArrayBuffer[]): boolean
    transfer<T>(value: T, buffers: ArrayBuffer[]): T
    list(): { window: string; surface: number }[]
  }
}
interface PageHew {
  plugin: { id: string; version: string }
  window: { id: string; params: unknown; onParams(fn: (params: unknown) => void): () => void }
  background: {
    call(name: string, params?: unknown, opts?: { timeout_ms?: number; transfer?: ArrayBuffer[] }): Promise<unknown>
    on(event: string, fn: (data: any) => void): () => void
  }
  units: Units
  theme: 'light' | 'dark'
  onThemeChange(fn: (theme: 'light' | 'dark') => void): () => void
}

// ------------------------------------------------------------------ fixtures

const HELLO: HostToRealm = {
  t: 'hello',
  plugin: 'com.example.win',
  version: '0.1.0',
  realm: 'background',
  document: 'doc_1',
  document_id: null,
  document_epoch: 0,
  locale: 'en',
  theme: 'dark',
  grant: '{"plugin":"com.example.win"}',
  api: 1,
  activation: 'surface',
  features: [],
}
const UNITS = { t: 'units', format: 'm', precision: 3, locale: 'en' }
const THEME = { t: 'theme', theme: 'dark', tokens: { '--hew-surface': '#000000', '--hew-text': '#ffffff' } }

const opened: MessagePort[] = []
afterEach(() => {
  for (const port of opened.splice(0)) port.close()
  vi.useRealTimers()
})

function channel(): MessageChannel {
  const c = new MessageChannel()
  opened.push(c.port1, c.port2)
  return c
}

/** Real ports deliver on a later turn; this lets them. */
const settle = (): Promise<void> => new Promise((r) => setTimeout(r, 30))

function background(): { rt: Runtime; hew: BackgroundHew; sent: RealmToHost[]; open: (window: string, surface: number, port: MessagePort) => void; gone: (window: string, surface: number, reason?: string) => void } {
  const sent: RealmToHost[] = []
  const rt = createRuntime({
    post: (m) => {
      sent.push(m)
    },
    console: { log: () => {}, info: () => {}, warn: () => {}, error: () => {} },
    now: () => Date.now(),
  })
  const receive = rt.receive as (m: unknown, ports?: readonly MessagePort[]) => void
  rt.receive(HELLO)
  rt.receive(UNITS)
  rt.receive(THEME)
  return {
    rt,
    hew: rt.hew as unknown as BackgroundHew,
    sent,
    open: (window, surface, port) => receive({ t: 'surface_open', window, surface, params: '{}' }, [port]),
    gone: (window, surface, reason = 'user') => receive({ t: 'surface_gone', window, surface, reason }),
  }
}

function pageRuntime(port: MessagePort, opts: { window?: string; params?: string; errors?: string[] } = {}) {
  const rt = createSurfaceRuntime({
    plugin: { id: 'com.example.win', version: '0.1.0' },
    window: { id: opts.window ?? 'main', params: opts.params ?? '{}' },
    port,
    reportError: (message: string) => opts.errors?.push(message),
  }) as { hew: unknown; receive(m: unknown): void; start(): void }
  return { rt, hew: rt.hew as PageHew }
}

/** A background and one of its windows' pages, started. */
function pair(errors: string[] = []) {
  const bg = background()
  const c = channel()
  bg.open('main', 1, c.port1)
  const page = pageRuntime(c.port2, { errors })
  page.rt.receive(UNITS)
  page.rt.receive(THEME)
  page.rt.start()
  return { bg, page, errors }
}

/** The background's end only: the test plays the page with a bare port. */
function barePage() {
  const bg = background()
  const c = channel()
  bg.open('main', 1, c.port1)
  const got: any[] = []
  c.port2.onmessage = (e: MessageEvent) => got.push(e.data)
  return { bg, send: (m: unknown) => c.port2.postMessage(m), got }
}

/** The page's end only: the test plays the background with a bare port. */
function bareBackground() {
  const c = channel()
  const got: any[] = []
  c.port1.onmessage = (e: MessageEvent) => got.push(e.data)
  const page = pageRuntime(c.port2)
  page.rt.start()
  return { page, got, send: (m: unknown) => c.port1.postMessage(m) }
}

const filled = (n: number): ArrayBuffer => {
  const bytes = new Uint8Array(n)
  for (let i = 0; i < n; i += 4093) bytes[i] = (i % 251) + 1
  return bytes.buffer
}

/** Byte equality without vitest's per-element deep compare (slow on 1 MiB). */
const sameBytes = (a: ArrayBuffer, b: Uint8Array): boolean => Buffer.from(a).equals(b)

const rejection = async (p: Promise<unknown>): Promise<{ name: string; message: string; detail: unknown }> => {
  const e = await p.then(
    (v) => {
      throw new Error(`resolved with ${JSON.stringify(v)}`)
    },
    (e: unknown) => e,
  )
  expect(e, 'a rejection is a HewRefusal').toBeInstanceOf(HewRefusal)
  return e as HewRefusal
}

// -------------------------------------------------------------------- tests

describe('calls from a window to the background', () => {
  beforeEach((ctx) => requiresPreview(ctx, 'plugins'))

  it("C29: a call returns the handler's value, and tells the handler which window and surface asked", async () => {
    const { bg, page } = pair()
    const seen: unknown[] = []
    bg.hew.surfaces.handle('add', (p: { a: number; b: number }, ctx) => {
      seen.push([ctx.window, ctx.surface, ctx.signal.aborted])
      return { sum: p.a + p.b }
    })
    await expect(page.hew.background.call('add', { a: 2, b: 3 })).resolves.toEqual({ sum: 5 })
    expect(seen).toEqual([['main', 1, false]])
  })

  it('C29: an async value is awaited, and params are cloned, not shared', async () => {
    const { bg, page } = pair()
    bg.hew.surfaces.handle('echo', async (p: { list: number[] }) => {
      p.list.push(99)
      return p
    })
    const mine = { list: [1] }
    await expect(page.hew.background.call('echo', mine)).resolves.toEqual({ list: [1, 99] })
    expect(mine.list).toEqual([1])
  })

  it('C29: a 1 MiB ArrayBuffer in transfer arrives with its bytes and is detached on the sender, both directions', async () => {
    const { bg, page } = pair()
    const out = filled(1 << 20)
    const expected = new Uint8Array(out.slice(0))
    let reply: ArrayBuffer | null = null
    bg.hew.surfaces.handle('bytes', (p: { buffer: ArrayBuffer }) => {
      expect(sameBytes(p.buffer, expected), 'bytes arrived intact in the background').toBe(true)
      reply = p.buffer
      return bg.hew.surfaces.transfer({ back: p.buffer }, [p.buffer])
    })
    const call = page.hew.background.call('bytes', { buffer: out }, { transfer: [out] })
    expect(out.byteLength, 'detached on the page as soon as it was sent').toBe(0)
    const result = (await call) as { back: ArrayBuffer }
    expect(sameBytes(result.back, expected), 'bytes came back intact').toBe(true)
    expect(reply!.byteLength, 'detached in the background once replied').toBe(0)
  })

  it('a buffer not named by transfer is copied, not detached', async () => {
    const { bg, page } = pair()
    let kept: ArrayBuffer | null = null
    bg.hew.surfaces.handle('copy', () => {
      kept = filled(1024)
      return { kept }
    })
    const result = (await page.hew.background.call('copy')) as { kept: ArrayBuffer }
    expect(result.kept.byteLength).toBe(1024)
    expect(kept!.byteLength).toBe(1024)
  })

  it('a handler registered again under a name replaces the first; a bad name throws TypeError', async () => {
    const { bg, page } = pair()
    bg.hew.surfaces.handle('a.b:c-d_1', () => 'first')
    bg.hew.surfaces.handle('a.b:c-d_1', () => 'second')
    await expect(page.hew.background.call('a.b:c-d_1')).resolves.toBe('second')
    for (const bad of ['', 'has space', 'x'.repeat(65), 'é', 'a/b']) {
      expect(() => bg.hew.surfaces.handle(bad, () => 1), JSON.stringify(bad)).toThrow(TypeError)
    }
    expect(() => bg.hew.surfaces.handle('x'.repeat(64), () => 1)).not.toThrow()
  })

  it('calls from two windows are answered to the one that asked', async () => {
    const bg = background()
    const one = channel()
    const two = channel()
    bg.open('main', 1, one.port1)
    bg.open('other', 2, two.port1)
    const a = pageRuntime(one.port2)
    const b = pageRuntime(two.port2, { window: 'other' })
    a.rt.start()
    b.rt.start()
    bg.hew.surfaces.handle('who', (_p, ctx) => `${ctx.window}:${ctx.surface}`)
    await expect(Promise.all([a.hew.background.call('who'), b.hew.background.call('who')])).resolves.toEqual(['main:1', 'other:2'])
  })

  it("C30: a handler's HewRefusal reaches the page with its name, explanation and detail", async () => {
    const { bg, page } = pair()
    bg.hew.surfaces.handle('refuse', () => {
      throw new HewRefusal('part_missing', 'There is no such part.', { part: 7 })
    })
    const e = await rejection(page.hew.background.call('refuse'))
    expect(e.name).toBe('part_missing')
    expect(e.message).toBe('There is no such part.')
    expect(e.detail).toEqual({ part: 7 })
    bg.hew.surfaces.handle('later', () => Promise.reject(new HewRefusal('later_refused', 'No.')))
    expect((await rejection(page.hew.background.call('later'))).name).toBe('later_refused')
  })

  it('C30: no_handler when the background has no handler of that name', async () => {
    const { page } = pair()
    expect((await rejection(page.hew.background.call('nobody'))).name).toBe('no_handler')
  })

  it('C30: handler_failed for any other throw, with the message cut to 2,000, and for a value that cannot be cloned', async () => {
    const { bg, page } = pair()
    bg.hew.surfaces.handle('bug', () => {
      throw new TypeError('x'.repeat(5_000))
    })
    const e = await rejection(page.hew.background.call('bug'))
    expect(e.name).toBe('handler_failed')
    expect(e.message.length).toBeLessThanOrEqual(2_000)
    expect(e.message.startsWith('xxxx')).toBe(true)
    bg.hew.surfaces.handle('fn', () => ({ f: () => 1 }))
    expect((await rejection(page.hew.background.call('fn'))).name).toBe('handler_failed')
    bg.hew.surfaces.handle('good', () => 1)
    await expect(page.hew.background.call('good'), 'the port still works').resolves.toBe(1)
  })

  it('C30: invalid_call for a bad timeout, uncloneable params or a detached buffer, and nothing is sent', async () => {
    const { page, got } = bareBackground()
    for (const timeout_ms of [0, -1, 1.5, 600_001, Number.NaN, Number.POSITIVE_INFINITY]) {
      expect((await rejection(page.hew.background.call('x', {}, { timeout_ms }))).name, String(timeout_ms)).toBe('invalid_call')
    }
    expect((await rejection(page.hew.background.call('x', { f: () => 1 }))).name).toBe('invalid_call')
    const gone = new ArrayBuffer(8)
    structuredClone(gone, { transfer: [gone] })
    expect((await rejection(page.hew.background.call('x', { gone }, { transfer: [gone] }))).name).toBe('invalid_call')
    await settle()
    expect(got).toEqual([])
  })

  it('a call is sent as {t, id, name, params} with ids from 1, increasing', async () => {
    const { page, got } = bareBackground()
    void page.hew.background.call('one', { a: 1 }).catch(() => {})
    void page.hew.background.call('two').catch(() => {})
    await vi.waitFor(() => expect(got).toHaveLength(2))
    expect(got.map((m) => [m.t, m.id, m.name])).toEqual([
      ['call', 1, 'one'],
      ['call', 2, 'two'],
    ])
    expect(got[0].params).toEqual({ a: 1 })
  })

  it('timeout_ms accepts 1 and 600,000', async () => {
    const { page, got } = bareBackground()
    void page.hew.background.call('a', null, { timeout_ms: 600_000 }).catch(() => {})
    expect((await rejection(page.hew.background.call('b', null, { timeout_ms: 1 }))).name).toBe('timeout')
    await vi.waitFor(() => expect(got.filter((m) => m.t === 'call')).toHaveLength(2))
  })

  it('C30: too_many_calls for the 65th call in flight, with nothing sent for it; a reply frees a place', async () => {
    const { page, got, send } = bareBackground()
    const calls = Array.from({ length: 64 }, (_, i) => page.hew.background.call('slow', i))
    for (const c of calls) c.catch(() => {})
    expect((await rejection(page.hew.background.call('slow', 64))).name).toBe('too_many_calls')
    await settle()
    expect(got.filter((m) => m.t === 'call')).toHaveLength(64)
    send({ t: 'reply', id: got[0].id, ok: true, value: 'done' })
    await expect(calls[0]).resolves.toBe('done')
    void page.hew.background.call('slow', 65).catch(() => {})
    await vi.waitFor(() => expect(got.filter((m) => m.t === 'call')).toHaveLength(65))
  })

  it('C30: the background answers too_many_calls past 64 in flight from one surface, and no_handler or invalid_call as the message earns', async () => {
    const { bg, send, got } = barePage()
    bg.hew.surfaces.handle('hang', () => new Promise(() => {}))
    for (let id = 1; id <= 65; id++) send({ t: 'call', id, name: 'hang', params: null })
    await vi.waitFor(() => expect(got).toHaveLength(1))
    expect(got[0]).toMatchObject({ t: 'reply', id: 65, ok: false, error: { name: 'too_many_calls' } })

    const second = barePage()
    second.send({ t: 'call', id: 1, name: 'nobody', params: null })
    second.send({ t: 'call', id: 2, name: 'bad name', params: null })
    second.send({ t: 'call', id: 3, params: null })
    second.send({ t: 'nonsense', id: 4 })
    second.send({ t: 'call', name: 'nobody' })
    second.send('junk')
    second.send(null)
    await vi.waitFor(() => expect(second.got).toHaveLength(4))
    await settle()
    expect(second.got.map((m) => [m.id, m.ok, m.error.name]).sort()).toEqual([
      [1, false, 'no_handler'],
      [2, false, 'invalid_call'],
      [3, false, 'invalid_call'],
      [4, false, 'invalid_call'],
    ])
    for (const m of second.got) {
      expect(m.t).toBe('reply')
      expect(typeof m.error.message).toBe('string')
      expect(m.error).toHaveProperty('detail')
    }
  })

  it('with no command open, a handler of a call from a window sends no forward on its bus calls', async () => {
    const { bg, page } = pair()
    bg.hew.surfaces.handle('scene', () => {
      void (bg.rt.hew.api.query.scene({}) as Promise<unknown>)
      return 'sent'
    })
    await page.hew.background.call('scene')
    const bus = bg.sent.filter((m) => m.t === 'bus')
    expect(bus).toHaveLength(1)
    expect(bus[0]).not.toHaveProperty('forward')
  })

  it("while a command is open, a window handler's bus calls carry that command's forward", async () => {
    const { bg, page } = pair()
    let finish: () => void = () => {}
    let running = false
    bg.rt.hew.commands.handle('work', () => {
      running = true
      return new Promise((r) => (finish = () => r({})))
    })
    bg.hew.surfaces.handle('scene', () => {
      void (bg.rt.hew.api.query.scene({}) as Promise<unknown>)
      return 'sent'
    })
    bg.rt.receive({ t: 'forward', id: 7, local: 'work', params: '{}', caller: '{}', timeout_ms: 30_000 })
    await vi.waitFor(() => expect(running).toBe(true))
    await page.hew.background.call('scene')
    const bus = bg.sent.filter((m) => m.t === 'bus')
    expect(bus).toHaveLength(1)
    expect(bus[0]).toHaveProperty('forward', 7)
    finish()
  })

  it("C31: a call that outlives timeout_ms rejects timeout, sends cancel, and the handler's signal aborts; no reply follows", async () => {
    const { bg, page } = pair()
    let signal: AbortSignal | null = null
    let finish: (v: unknown) => void = () => {}
    bg.hew.surfaces.handle('slow', (_p, ctx) => {
      signal = ctx.signal
      return new Promise((r) => (finish = r))
    })
    expect((await rejection(page.hew.background.call('slow', {}, { timeout_ms: 60 }))).name).toBe('timeout')
    await vi.waitFor(() => expect(signal?.aborted).toBe(true))
    finish('late')

    const bare = bareBackground()
    expect((await rejection(bare.page.hew.background.call('slow', {}, { timeout_ms: 40 }))).name).toBe('timeout')
    await vi.waitFor(() => expect(bare.got.map((m) => m.t)).toEqual(['call', 'cancel']))
    expect(bare.got[1]).toEqual({ t: 'cancel', id: bare.got[0].id })
  })

  it("a cancel's reply is not sent", async () => {
    const { bg, send, got } = barePage()
    let finish: (v: unknown) => void = () => {}
    let signal: AbortSignal | null = null
    bg.hew.surfaces.handle('slow', (_p, ctx) => {
      signal = ctx.signal
      return new Promise((r) => (finish = r))
    })
    send({ t: 'call', id: 1, name: 'slow', params: null })
    await vi.waitFor(() => expect(signal).not.toBeNull())
    send({ t: 'cancel', id: 1 })
    await vi.waitFor(() => expect(signal!.aborted).toBe(true))
    finish('late')
    await settle()
    expect(got).toEqual([])
  })

  it('the default timeout is 30 seconds', async () => {
    const { page } = bareBackground()
    vi.useFakeTimers({ toFake: ['setTimeout', 'clearTimeout', 'Date'] })
    let outcome: string | null = null
    page.hew.background.call('slow').catch((e: Error) => (outcome = e.name))
    await vi.advanceTimersByTimeAsync(29_999)
    expect(outcome).toBeNull()
    await vi.advanceTimersByTimeAsync(2)
    expect(outcome).toBe('timeout')
  })

  it('C30: stopped rejects every pending call background_stopped, and every later one, with nothing sent', async () => {
    const { page, got } = bareBackground()
    const pending = [page.hew.background.call('a'), page.hew.background.call('b')]
    const ends = pending.map(rejection)
    await vi.waitFor(() => expect(got).toHaveLength(2))
    page.rt.receive({ t: 'stopped' })
    expect((await Promise.all(ends)).map((e) => e.name)).toEqual(['background_stopped', 'background_stopped'])
    expect((await rejection(page.hew.background.call('c'))).name).toBe('background_stopped')
    await settle()
    expect(got).toHaveLength(2)
  })

  it('a reply for an unknown or finished call is ignored', async () => {
    const { page, got, send } = bareBackground()
    const call = page.hew.background.call('a')
    await vi.waitFor(() => expect(got).toHaveLength(1))
    send({ t: 'reply', id: 99, ok: true, value: 'stranger' })
    send({ t: 'reply', id: got[0].id, ok: true, value: 'mine' })
    send({ t: 'reply', id: got[0].id, ok: true, value: 'again' })
    await expect(call).resolves.toBe('mine')
  })
})

describe('events from the background to a window', () => {
  beforeEach((ctx) => requiresPreview(ctx, 'plugins'))

  it('C10 (page side): what the background posts before the page starts its port reaches a listener registered by then', async () => {
    const bg = background()
    const c = channel()
    bg.open('main', 1, c.port1)
    expect(bg.hew.surfaces.post('main', 'early', { n: 1 })).toBe(true)
    const page = pageRuntime(c.port2)
    await settle()
    const seen: unknown[] = []
    page.hew.background.on('early', (d) => seen.push(d))
    await settle()
    expect(seen, 'held until the boot script starts the port').toEqual([])
    page.rt.start()
    await vi.waitFor(() => expect(seen).toEqual([{ n: 1 }]))
  })

  it('post reaches every listener of that event in order, unsubscribe stops one, and an event nobody hears is dropped', async () => {
    const { bg, page } = pair()
    const seen: string[] = []
    const off = page.hew.background.on('tick', (d) => seen.push(`first:${d}`))
    page.hew.background.on('tick', (d) => seen.push(`second:${d}`))
    bg.hew.surfaces.post('main', 'unheard', 1)
    bg.hew.surfaces.post('main', 'tick', 'a')
    await vi.waitFor(() => expect(seen).toEqual(['first:a', 'second:a']))
    off()
    bg.hew.surfaces.post('main', 'tick', 'b')
    await vi.waitFor(() => expect(seen).toEqual(['first:a', 'second:a', 'second:b']))
  })

  it('a listener that throws is reported and the others still run', async () => {
    const errors: string[] = []
    const { bg, page } = pair(errors)
    const seen: string[] = []
    page.hew.background.on('tick', () => {
      throw new Error('listener broke')
    })
    page.hew.background.on('tick', () => seen.push('second'))
    bg.hew.surfaces.post('main', 'tick')
    await vi.waitFor(() => expect(seen).toEqual(['second']))
    expect(errors.join('\n')).toContain('listener broke')
  })

  it('post transfers the buffers named and detaches them in the background', async () => {
    const { bg, page } = pair()
    const seen: ArrayBuffer[] = []
    page.hew.background.on('data', (d: { buffer: ArrayBuffer }) => seen.push(d.buffer))
    const buffer = filled(1 << 20)
    const expected = new Uint8Array(buffer.slice(0))
    expect(bg.hew.surfaces.post('main', 'data', { buffer }, [buffer])).toBe(true)
    expect(buffer.byteLength).toBe(0)
    await vi.waitFor(() => expect(seen).toHaveLength(1))
    expect(sameBytes(seen[0], expected), 'bytes arrived intact').toBe(true)
  })

  it('post returns false with no open window, and throws when the data cannot be cloned', () => {
    const { bg } = pair()
    expect(bg.hew.surfaces.post('absent', 'tick', 1)).toBe(false)
    expect(() => bg.hew.surfaces.post('main', 'tick', () => 1)).toThrow()
  })
})

describe('windows coming and going', () => {
  beforeEach((ctx) => requiresPreview(ctx, 'plugins'))

  it('list names every open window with its surface, and surface_gone takes one off', () => {
    const bg = background()
    expect(bg.hew.surfaces.list()).toEqual([])
    bg.open('main', 1, channel().port1)
    bg.open('other', 2, channel().port1)
    expect(bg.hew.surfaces.list()).toEqual([
      { window: 'main', surface: 1 },
      { window: 'other', surface: 2 },
    ])
    bg.gone('main', 1)
    expect(bg.hew.surfaces.list()).toEqual([{ window: 'other', surface: 2 }])
    expect(bg.hew.surfaces.post('main', 'tick')).toBe(false)
  })

  it('C32: surface_gone aborts the signal of every handler still running for that surface, and no reply is sent', async () => {
    const { bg, send, got } = barePage()
    const signals: AbortSignal[] = []
    const finishes: ((v: unknown) => void)[] = []
    bg.hew.surfaces.handle('slow', (_p, ctx) => {
      signals.push(ctx.signal)
      return new Promise((r) => finishes.push(r))
    })
    send({ t: 'call', id: 1, name: 'slow', params: null })
    send({ t: 'call', id: 2, name: 'slow', params: null })
    await vi.waitFor(() => expect(signals).toHaveLength(2))
    bg.gone('main', 1)
    expect(signals.map((s) => s.aborted)).toEqual([true, true])
    expect(bg.hew.surfaces.list()).toEqual([])
    for (const finish of finishes) finish('late')
    await settle()
    expect(got).toEqual([])
  })

  it('C32: unloading the realm aborts the signals of calls from every window', async () => {
    const { bg, send } = barePage()
    let signal: AbortSignal | null = null
    bg.hew.surfaces.handle('slow', (_p, ctx) => {
      signal = ctx.signal
      return new Promise(() => {})
    })
    send({ t: 'call', id: 1, name: 'slow', params: null })
    await vi.waitFor(() => expect(signal).not.toBeNull())
    bg.rt.receive({ t: 'unload', reason: 'disable' })
    expect(signal!.aborted).toBe(true)
    expect(bg.hew.surfaces.list()).toEqual([])
  })

  it('a gone window that is opened again, as a new surface, answers calls on its new port only', async () => {
    const bg = background()
    bg.open('main', 1, channel().port1)
    bg.gone('main', 1, 'host')
    const next = channel()
    bg.open('main', 2, next.port1)
    const page = pageRuntime(next.port2)
    page.rt.start()
    bg.hew.surfaces.handle('who', (_p, ctx) => ctx.surface)
    await expect(page.hew.background.call('who')).resolves.toBe(2)
    expect(bg.hew.surfaces.list()).toEqual([{ window: 'main', surface: 2 }])
  })
})

describe('the page runtime', () => {
  beforeEach((ctx) => requiresPreview(ctx, 'plugins'))

  it('names the plugin and window, and parses its params', () => {
    const page = pageRuntime(channel().port2, { window: 'parts', params: '{"part":7}' })
    expect(page.hew.plugin).toEqual({ id: 'com.example.win', version: '0.1.0' })
    expect(page.hew.window.id).toBe('parts')
    expect(page.hew.window.params).toEqual({ part: 7 })
  })

  it('a params message replaces the params and tells onParams listeners, until they unsubscribe', () => {
    const page = pageRuntime(channel().port2, { params: '{"part":7}' })
    const seen: unknown[] = []
    const off = page.hew.window.onParams((p) => seen.push(p))
    page.rt.receive({ t: 'params', params: '{"part":8}' })
    expect(page.hew.window.params).toEqual({ part: 8 })
    off()
    page.rt.receive({ t: 'params', params: '[1]' })
    expect(page.hew.window.params).toEqual([1])
    expect(seen).toEqual([{ part: 8 }])
  })
})

// ------------------------------------------------------------ units and theme

type Realm = { name: string; make: () => { units: Units; theme: () => string | null; onThemeChange: PageHew['onThemeChange']; receive: (m: unknown) => void } }

const REALMS: Realm[] = [
  {
    name: 'the background',
    make: () => {
      const bg = background()
      return { units: bg.hew.units, theme: () => bg.hew.theme, onThemeChange: (fn) => bg.hew.onThemeChange(fn), receive: (m) => bg.rt.receive(m) }
    },
  },
  {
    name: 'a window page',
    make: () => {
      const page = pageRuntime(channel().port2)
      page.rt.receive(UNITS)
      page.rt.receive(THEME)
      return { units: page.hew.units, theme: () => page.hew.theme, onThemeChange: (fn) => page.hew.onThemeChange(fn), receive: (m) => page.rt.receive(m) }
    },
  },
]

for (const realm of REALMS) {
  describe(`units and theme in ${realm.name}`, () => {
    beforeEach((ctx) => requiresPreview(ctx, 'plugins'))

    it('keeps the last units and calls onChange only when a field differs', () => {
      const r = realm.make()
      expect(r.units.state()).toEqual({ format: 'm', precision: 3, locale: 'en' })
      const fn = vi.fn()
      const off = r.units.onChange(fn)
      r.receive({ ...UNITS })
      expect(fn, 'an identical message').not.toHaveBeenCalled()
      for (const [i, change] of [{ format: 'mm' }, { precision: 'exact' }, { locale: 'de' }].entries()) {
        const next = { ...UNITS, ...r.units.state(), ...change }
        r.receive(next)
        expect(fn, JSON.stringify(change)).toHaveBeenCalledTimes(i + 1)
      }
      expect(r.units.state()).toEqual({ format: 'mm', precision: 'exact', locale: 'de' })
      off()
      r.receive(UNITS)
      expect(fn).toHaveBeenCalledTimes(3)
      expect(r.units.state()).toEqual({ format: 'm', precision: 3, locale: 'en' })
    })

    it("state() is a copy: changing it does not change what is kept", () => {
      const r = realm.make()
      r.units.state().format = 'mm'
      expect(r.units.state().format).toBe('m')
    })

    it('keeps the last theme; onThemeChange fires for a changed theme or any changed token, and not for a repeat', () => {
      const r = realm.make()
      expect(r.theme()).toBe('dark')
      const fn = vi.fn()
      const off = r.onThemeChange(fn)
      r.receive({ ...THEME, tokens: { ...THEME.tokens } })
      expect(fn).not.toHaveBeenCalled()
      r.receive({ ...THEME, tokens: { ...THEME.tokens, '--hew-text': '#eeeeee' } })
      expect(fn).toHaveBeenCalledTimes(1)
      expect(fn).toHaveBeenLastCalledWith('dark')
      r.receive({ t: 'theme', theme: 'light', tokens: { ...THEME.tokens, '--hew-text': '#eeeeee' } })
      expect(fn).toHaveBeenCalledTimes(2)
      expect(fn).toHaveBeenLastCalledWith('light')
      expect(r.theme()).toBe('light')
      off()
      r.receive(THEME)
      expect(fn).toHaveBeenCalledTimes(2)
      expect(r.theme()).toBe('dark')
    })

    it('C5: a token missing from a later theme keeps its last value, so leaving one out is not a change', () => {
      const r = realm.make()
      const fn = vi.fn()
      r.onThemeChange(fn)
      r.receive({ t: 'theme', theme: 'dark', tokens: { '--hew-surface': '#000000' } })
      expect(fn).not.toHaveBeenCalled()
      r.receive(THEME)
      expect(fn, 'the omitted token was still the same').not.toHaveBeenCalled()
      r.receive({ t: 'theme', theme: 'dark', tokens: { '--hew-surface': '#000000', '--hew-text': '#123456' } })
      expect(fn).toHaveBeenCalledTimes(1)
    })

    it('a throwing change listener does not stop the others', () => {
      const r = realm.make()
      const units = vi.fn()
      const theme = vi.fn()
      r.units.onChange(() => {
        throw new Error('units listener')
      })
      r.units.onChange(units)
      r.onThemeChange(() => {
        throw new Error('theme listener')
      })
      r.onThemeChange(theme)
      r.receive({ ...UNITS, format: 'cm' })
      r.receive({ ...THEME, theme: 'light' })
      expect(units).toHaveBeenCalledTimes(1)
      expect(theme).toHaveBeenCalledTimes(1)
    })
  })
}

describe('hew.ready in the background (C3)', () => {
  beforeEach((ctx) => requiresPreview(ctx, 'plugins'))

  it('resolves only once hello, units and theme have all arrived; hello_ack goes at hello', async () => {
    const sent: RealmToHost[] = []
    const rt = createRuntime({
      post: (m) => {
        sent.push(m)
      },
      console: { log: () => {}, info: () => {}, warn: () => {}, error: () => {} },
      now: () => 0,
    })
    let ready = false
    void rt.hew.ready.then(() => (ready = true))
    const turn = async (): Promise<void> => {
      for (let i = 0; i < 10; i++) await Promise.resolve()
    }
    rt.receive(HELLO)
    expect(sent[0]).toEqual({ t: 'hello_ack' })
    await turn()
    expect(ready, 'after hello alone').toBe(false)
    rt.receive(UNITS)
    await turn()
    expect(ready, 'after hello and units').toBe(false)
    rt.receive(THEME)
    await turn()
    expect(ready).toBe(true)
    const hew = rt.hew as unknown as BackgroundHew
    expect(hew.units.state()).toEqual({ format: 'm', precision: 3, locale: 'en' })
    expect(hew.theme).toBe('dark')
  })

  it('the pushed theme supersedes the one in hello', () => {
    const rt = createRuntime({
      post: () => {},
      console: { log: () => {}, info: () => {}, warn: () => {}, error: () => {} },
      now: () => 0,
    })
    rt.receive(HELLO)
    rt.receive(UNITS)
    rt.receive({ ...THEME, theme: 'light' })
    expect(rt.hew.theme).toBe('light')
  })
})
