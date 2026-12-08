/**
 * `hew.i18n` in the SDK (M5 D38): the language chain and merged messages
 * the host sends in `{ t: 'locale', chain, messages }` (D39), `t` over
 * `@lingui/core` and the MessageFormat compiler, `setLocale` through the
 * host command `hew.i18n.set_locale` (D40), `onChange`, and the `hew.t`
 * alias. In the background realm (`sdk/plugin/src/core.ts`) and in a
 * window's page (`surface.ts` through `surfaceRuntime.ts`).
 */

import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest'
import { requiresPreview } from '../test/requiresPreview'
import { createRuntime } from '../../../sdk/plugin/src/core'
import { createSurfaceRuntime } from '../../../sdk/plugin/src/surfaceRuntime'
import type { HostToRealm, RealmToHost } from '../../../sdk/plugin/src/protocol'
import { checkRealmMessage } from './realm/validate'

interface I18n {
  readonly locale: string | null
  readonly chain: string[]
  t(key: string, vars?: Record<string, string | number>): string
  setLocale(tag: string | null): Promise<void>
  onChange(fn: () => void): () => void
}
interface HewI18n {
  locale: string
  i18n: I18n
  t: I18n['t']
}

const HELLO: HostToRealm = {
  t: 'hello',
  plugin: 'com.example.parts',
  version: '0.1.0',
  realm: 'background',
  document: 'doc_1',
  document_id: null,
  document_epoch: 0,
  locale: 'en',
  theme: 'dark',
  grant: '{"plugin":"com.example.parts"}',
  api: 1,
  activation: 'command',
  features: [],
}

/** What the host sends: the chain and its catalogs merged, the first winning. */
const locale = (chain: string[], messages: Record<string, string> = {}): unknown => ({ t: 'locale', chain, messages })

const GERMAN = locale(['de', 'en'], {
  greeting: 'Hallo',
  hello: 'Hallo, {name}!',
  items: '{count, plural, one {# Teil} other {# Teile}}',
  who: '{gender, select, f {Sie} m {Er} other {Es}}',
  broken: '{count, plural, one {#',
  amount: '{n, number}',
  ['__proto__']: 'proto',
})

function realm() {
  const sent: RealmToHost[] = []
  const rt = createRuntime({
    post: (m) => {
      const checked = checkRealmMessage(structuredClone(m))
      if (!checked.ok) throw new Error(`the runtime sent something the host refuses: ${checked.reason}`)
      sent.push(m)
    },
    console: { log: () => {}, info: () => {}, warn: () => {}, error: () => {} },
    now: () => 0,
  })
  const receive = rt.receive as (m: unknown) => void
  receive(HELLO)
  const hew = rt.hew as unknown as HewI18n
  const flush = async (): Promise<void> => {
    for (let i = 0; i < 6; i++) await Promise.resolve()
  }
  const lastBus = (): { id: unknown; method: string; params: unknown } => {
    const bus = [...sent].reverse().find((m) => m.t === 'bus') as Extract<RealmToHost, { t: 'bus' }>
    return JSON.parse(bus.frame) as { id: unknown; method: string; params: unknown }
  }
  const answer = (body: object): void => receive({ t: 'bus', frame: JSON.stringify({ jsonrpc: '2.0', id: lastBus().id, ...body }) })
  return { hew, receive, sent, flush, lastBus, answer }
}

describe('hew.i18n in the background realm', () => {
  beforeEach((ctx) => requiresPreview(ctx, 'plugins'))

  it('has no chain and no locale before the host says, and t answers the key', () => {
    const { hew } = realm()
    expect(hew.i18n.chain).toEqual([])
    expect(hew.i18n.locale).toBeNull()
    expect(hew.i18n.t('greeting')).toBe('greeting')
  })

  it('is told the chain and the messages: locale is the first tag, chain all of them', () => {
    const { hew, receive } = realm()
    receive(GERMAN)
    expect(hew.i18n.locale).toBe('de')
    expect(hew.i18n.chain).toEqual(['de', 'en'])
    expect(hew.i18n.t('greeting')).toBe('Hallo')
  })

  it("leaves hew.locale as Hew's own language", () => {
    const { hew, receive } = realm()
    receive(GERMAN)
    expect(hew.locale).toBe('en')
  })

  it('has hew.t as the same function as hew.i18n.t', () => {
    const { hew, receive } = realm()
    expect(hew.t).toBe(hew.i18n.t)
    receive(GERMAN)
    expect(hew.t('greeting')).toBe('Hallo')
    expect(hew.t).toBe(hew.i18n.t)
  })

  it('replaces the messages and the chain with each message of the host', () => {
    const { hew, receive } = realm()
    receive(GERMAN)
    receive(locale(['en'], { other: 'Other' }))
    expect(hew.i18n.chain).toEqual(['en'])
    expect(hew.i18n.locale).toBe('en')
    expect(hew.t('other')).toBe('Other')
    expect(hew.t('greeting')).toBe('greeting')
    receive(locale([], {}))
    expect(hew.i18n.locale).toBeNull()
    expect(hew.i18n.chain).toEqual([])
  })

  describe('the limits, as the host keeps them (per catalog, in characters)', () => {
    it('takes a merged map of more than 5,000 messages: the limit is per catalog', () => {
      const { hew, receive } = realm()
      const many: Record<string, string> = {}
      for (let i = 0; i < 5_600; i++) many[`k${i}`] = `v${i}`
      receive(locale(['de', 'en'], many))
      expect(hew.i18n.chain).toEqual(['de', 'en'])
      expect(hew.t('k0')).toBe('v0')
      expect(hew.t('k5599')).toBe('v5599')
    })

    it('counts characters, not UTF-16 units: 4,000 astral characters is a message', () => {
      const { hew, receive } = realm()
      const astral = '😀'.repeat(4_000)
      const key = '😀'.repeat(128)
      receive(locale(['en'], { long: astral, [key]: 'astral key', greeting: 'Hello' }))
      expect(hew.i18n.chain).toEqual(['en'])
      expect(hew.t('long')).toBe(astral)
      expect(hew.t(key)).toBe('astral key')
    })

    it('drops only the entry over a limit, never the whole message', () => {
      const { hew, receive } = realm()
      receive(locale(['de', 'en'], { tooLong: 'x'.repeat(4_001), ['k'.repeat(129)]: 'long key', greeting: 'Hallo' }))
      expect(hew.i18n.chain).toEqual(['de', 'en'])
      expect(hew.t('greeting')).toBe('Hallo')
      expect(hew.t('tooLong')).toBe('tooLong')
      expect(hew.t('k'.repeat(129))).toBe('k'.repeat(129))
    })
  })

  describe('t', () => {
    it('puts variables into a message', () => {
      const { hew, receive } = realm()
      receive(GERMAN)
      expect(hew.t('hello', { name: 'Kurt' })).toBe('Hallo, Kurt!')
    })

    it('formats a plural and a select (ICU MessageFormat)', () => {
      const { hew, receive } = realm()
      receive(GERMAN)
      expect(hew.t('items', { count: 1 })).toBe('1 Teil')
      expect(hew.t('items', { count: 3 })).toBe('3 Teile')
      expect(hew.t('who', { gender: 'f' })).toBe('Sie')
      expect(hew.t('who', { gender: 'x' })).toBe('Es')
    })

    it("formats numbers in the chain's first language", () => {
      const { hew, receive } = realm()
      receive(GERMAN)
      expect(hew.t('amount', { n: 1234 })).toBe('1.234')
      receive(locale(['en'], { amount: '{n, number}' }))
      expect(hew.t('amount', { n: 1234 })).toBe('1,234')
    })

    it('uses the plural rules of the first tag of the chain', () => {
      const { hew, receive } = realm()
      const message = '{count, plural, one {# thing} other {# things}}'
      receive(locale(['en'], { items: message }))
      expect(hew.t('items', { count: 1 })).toBe('1 thing')
      expect(hew.t('items', { count: 0 })).toBe('0 things')
    })

    it('returns the key for a key in no catalog', () => {
      const { hew, receive } = realm()
      receive(GERMAN)
      expect(hew.t('not.there')).toBe('not.there')
      expect(hew.t('')).toBe('')
    })

    it('returns the key for a message that does not compile or format, and the rest of the catalog works', () => {
      const { hew, receive } = realm()
      receive(GERMAN)
      expect(hew.t('broken', { count: 2 })).toBe('broken')
      expect(hew.t('greeting')).toBe('Hallo')
    })

    it('never throws, whatever it is given', () => {
      const { hew, receive } = realm()
      receive(GERMAN)
      const t = hew.t as (key: unknown, vars?: unknown) => unknown
      for (const [key, vars] of [
        ['hello', undefined],
        ['hello', {}],
        ['hello', { name: null }],
        ['hello', { name: { toString: () => { throw new Error('boom') } } }],
        ['items', { count: 'many' }],
        ['items', { count: NaN }],
        ['items', null],
        ['who', { gender: Symbol('x') }],
        [undefined, undefined],
        [null, {}],
        [5, {}],
        [{}, {}],
      ] as [unknown, unknown][]) {
        expect(() => t(key, vars), `${String(key)} ${JSON.stringify(vars)}`).not.toThrow()
        expect(typeof t(key, vars)).toBe('string')
      }
    })

    it('finds only keys the catalogs hold, as own keys', () => {
      const { hew, receive } = realm()
      receive(GERMAN)
      expect(hew.t('toString')).toBe('toString')
      expect(hew.t('constructor')).toBe('constructor')
      expect(hew.t('hasOwnProperty')).toBe('hasOwnProperty')
      expect(hew.t('__proto__')).toBe('proto')
      receive(locale(['en'], { greeting: 'Hello' }))
      expect(hew.t('__proto__')).toBe('__proto__')
    })

    it('does not run a message as code', () => {
      const { hew, receive } = realm()
      const g = globalThis as { __hewI18nRan?: boolean }
      receive(locale(['en'], { evil: "{n, plural, other {'}'); globalThis.__hewI18nRan = true; ('}}", also: '${globalThis.__hewI18nRan = true}' }))
      hew.t('evil', { n: 1 })
      hew.t('also')
      expect(g.__hewI18nRan).toBeUndefined()
    })
  })

  describe('onChange', () => {
    it('is called after each message of the host, with the new language in place', () => {
      const { hew, receive } = realm()
      const seen: string[] = []
      hew.i18n.onChange(() => seen.push(`${hew.i18n.locale}:${hew.t('greeting')}`))
      receive(GERMAN)
      receive(locale(['en'], { greeting: 'Hello' }))
      expect(seen).toEqual(['de:Hallo', 'en:Hello'])
    })

    it('stops with the function it returned, and a listener that throws does not stop the others', () => {
      const { hew, receive } = realm()
      const first = vi.fn()
      const second = vi.fn()
      hew.i18n.onChange(() => {
        throw new Error('bad listener')
      })
      const off = hew.i18n.onChange(first)
      hew.i18n.onChange(second)
      expect(() => receive(GERMAN)).not.toThrow()
      off()
      receive(locale(['en']))
      expect(first).toHaveBeenCalledTimes(1)
      expect(second).toHaveBeenCalledTimes(2)
    })
  })

  describe('setLocale', () => {
    it('asks the host for hew.i18n.set_locale and is done with its answer', async () => {
      const { hew, flush, lastBus, answer } = realm()
      let done = false
      const set = hew.i18n.setLocale('de').then(() => (done = true))
      await flush()
      expect(lastBus()).toMatchObject({ method: 'hew.i18n.set_locale', params: { locale: 'de' } })
      expect(done).toBe(false)
      answer({ result: {} })
      await set
      expect(done).toBe(true)
    })

    it('clears the override with null', async () => {
      const { hew, flush, lastBus, answer } = realm()
      const set = hew.i18n.setLocale(null)
      await flush()
      expect(lastBus()).toMatchObject({ method: 'hew.i18n.set_locale', params: { locale: null } })
      answer({ result: {} })
      await set
    })

    it('does not change the language itself: the host does, with a locale message', async () => {
      const { hew, flush, answer, receive } = realm()
      receive(locale(['en'], { greeting: 'Hello' }))
      const set = hew.i18n.setLocale('de')
      await flush()
      answer({ result: {} })
      await set
      expect(hew.i18n.locale).toBe('en')
      receive(GERMAN)
      expect(hew.i18n.locale).toBe('de')
    })

    it('is refused when the host refuses the tag (invalid_params)', async () => {
      const { hew, flush, answer } = realm()
      const set = hew.i18n.setLocale('not a tag!')
      await flush()
      answer({ error: { code: -32602, message: 'invalid params' } })
      await expect(set).rejects.toBeInstanceOf(Error)
    })
  })
})

describe("hew.i18n in a window's page", () => {
  beforeEach((ctx) => requiresPreview(ctx, 'plugins'))
  const ports: MessagePort[] = []
  afterEach(() => {
    for (const port of ports.splice(0)) port.close()
  })

  function page() {
    const c = new MessageChannel()
    ports.push(c.port1, c.port2)
    const rt = createSurfaceRuntime({
      plugin: { id: 'com.example.parts', version: '0.1.0' },
      window: { id: 'main', params: '{}' },
      port: c.port2,
      reportError: () => {},
    }) as { hew: unknown; receive(m: unknown): void; start(): void }
    rt.receive({ t: 'units', format: 'm', precision: 3, locale: 'en' })
    rt.receive({ t: 'theme', theme: 'dark', tokens: {} })
    rt.start()
    return { rt, hew: rt.hew as HewI18n }
  }

  it('has no chain before the host says, and t answers the key', () => {
    const { hew } = page()
    expect(hew.i18n.chain).toEqual([])
    expect(hew.i18n.locale).toBeNull()
    expect(hew.t('greeting')).toBe('greeting')
  })

  it('is told the same locale message, with t, onChange and the hew.t alias', () => {
    const { hew, rt } = page()
    const seen: string[] = []
    hew.i18n.onChange(() => seen.push(`${hew.i18n.locale}:${hew.t('hello', { name: 'Kurt' })}`))
    expect(hew.t).toBe(hew.i18n.t)
    rt.receive(GERMAN)
    expect(hew.i18n.chain).toEqual(['de', 'en'])
    expect(hew.t('items', { count: 2 })).toBe('2 Teile')
    expect(hew.t('broken', { count: 2 })).toBe('broken')
    expect(hew.t('missing')).toBe('missing')
    rt.receive(locale(['en'], { hello: 'Hello, {name}!' }))
    expect(seen).toEqual(['de:Hallo, Kurt!', 'en:Hello, Kurt!'])
  })

  it('has setLocale', () => {
    const { hew } = page()
    expect(typeof hew.i18n.setLocale).toBe('function')
  })
})
