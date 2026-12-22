/**
 * The SDK runtime (`sdk/plugin/src/core.ts`) against a fake port: what a
 * plugin's `hew` does, message by message.
 */

import { beforeEach, describe, expect, it, vi } from 'vitest'
import { requiresPreview } from '../test/requiresPreview'
import { createRuntime, HewRefusal } from '../../../sdk/plugin/src/core'
import { RUNTIME_LIMITS, type HostToRealm, type RealmToHost } from '../../../sdk/plugin/src/protocol'
import { checkRealmMessage } from './realm/validate'
import { readForwardReply } from './hostCore'

const HELLO: HostToRealm = {
  t: 'hello',
  plugin: 'com.example.hello',
  version: '0.1.0',
  realm: 'background',
  document: 'doc_1',
  document_id: null,
  document_epoch: 0,
  locale: 'en',
  theme: 'dark',
  grant: '{"plugin":"com.example.hello"}',
  api: 1,
  activation: 'command',
  features: ['background.worker'],
}

function setup() {
  const sent: RealmToHost[] = []
  const spies = { log: vi.fn(), info: vi.fn(), warn: vi.fn(), error: vi.fn() }
  const consoleSink = { ...spies }
  let now = 0
  const rt = createRuntime({
    post: (m) => {
      // Every message the runtime sends passes the host's validator.
      const checked = checkRealmMessage(structuredClone(m))
      if (!checked.ok) throw new Error(`the runtime sent something the host refuses: ${checked.reason}`)
      sent.push(m)
    },
    console: consoleSink,
    now: () => now,
  })
  const flush = async () => {
    for (let i = 0; i < 5; i++) await Promise.resolve()
  }
  const last = <T extends RealmToHost['t']>(t: T) => [...sent].reverse().find((m) => m.t === t) as Extract<RealmToHost, { t: T }>
  const answerBus = (result: unknown) => {
    const bus = last('bus')
    const id = (JSON.parse(bus.frame) as { id: unknown }).id
    rt.receive({ t: 'bus', frame: JSON.stringify({ jsonrpc: '2.0', id, result }) })
  }
  return { rt, sent, consoleSink, spies, flush, last, answerBus, setNow: (n: number) => (now = n) }
}

describe('the SDK runtime', () => {
  beforeEach((ctx) => requiresPreview(ctx, 'plugins'))

  // D27 (PLG-1): a failed command is not a failed plugin.
  it.each([
    ['throws', () => { throw new TypeError('oops') }, 'TypeError: oops'],
    ['rejects', () => Promise.reject(new Error('rejected')), 'Error: rejected'],
    ['throws what is no Error', () => { throw 'just words' }, 'just words'],
    ['returns a bigint', () => ({ n: 10n }), 'could not be sent'],
    ['returns a cycle', () => { const o: Record<string, unknown> = {}; o.self = o; return o }, 'could not be sent'],
    ['returns a function', () => () => {}, 'could not be sent'],
    ['answers too big', () => ({ text: 'x'.repeat(RUNTIME_LIMITS.frameChars) }), 'too large to send'],
  ] as [string, () => unknown, string][])('a command that %s fails alone: a crashed reply, the reason on the console, and no error for the host', async (_how, handler, said) => {
    const { rt, flush, last, sent } = setup()
    rt.receive(HELLO)
    rt.hew.commands.handle('bad', handler)
    rt.hew.commands.handle('good', () => 'fine')
    const forward = (id: number, local: string): void =>
      rt.receive({ t: 'forward', id, local, params: '{}', caller: '{}', timeout_ms: 30_000 })

    forward(1, 'bad')
    await flush()
    expect(last('forward_reply')).toEqual({ t: 'forward_reply', id: 1, reply: '{"failed":"crashed"}' })
    expect(sent.filter((m) => m.t === 'error')).toEqual([])
    const errors = sent.filter((m) => m.t === 'console' && m.level === 'error')
    expect(JSON.stringify(errors)).toContain(said)
    forward(2, 'good')
    await flush()
    expect(last('forward_reply')).toEqual({ t: 'forward_reply', id: 2, reply: '{"ok":"fine"}' })
  })

  it('holds everything until hello, then acknowledges and sends it in order', async () => {
    const { rt, sent } = setup()
    rt.hew.commands.handle('greet', () => 'hi')
    ;(rt.hew as unknown as { api: { query: { scene(p: object): Promise<unknown> } } }).api.query.scene({})
    expect(sent).toEqual([])
    expect(rt.hew.plugin).toBeNull()
    rt.receive(HELLO)
    expect(sent[0]).toEqual({ t: 'hello_ack' })
    expect(sent[1]).toMatchObject({ t: 'bus' })
    expect(rt.hew.plugin).toMatchObject({ id: 'com.example.hello', document: 'doc_1', grant: { plugin: 'com.example.hello' } })
    expect(rt.hew.supports('background.worker')).toBe(true)
    expect(rt.hew.supports('surface.webgl')).toBe(false)
    rt.receive({ t: 'units', format: 'm', precision: 3, locale: 'en' })
    rt.receive({ t: 'theme', theme: 'dark', tokens: {} })
    await rt.hew.ready
  })

  it('answers a forward with the handler result, a refusal, or crashed for a thrown error', async () => {
    const { rt, flush, last, sent } = setup()
    rt.receive(HELLO)
    rt.hew.commands.handle('ok', (p) => ({ echo: p }))
    rt.hew.commands.handle('nothing', () => undefined)
    rt.hew.commands.handle('refuse', () => {
      throw new HewRefusal('too_big', 'That is too big.', { max: 3 })
    })
    rt.hew.commands.handle('bug', async () => {
      throw new TypeError('oops')
    })
    const forward = (id: number, local: string): void =>
      rt.receive({ t: 'forward', id, local, params: '{"name":"Kurt"}', caller: '{"identity":"live:1"}', timeout_ms: 30_000 })

    forward(1, 'ok')
    await flush()
    expect(JSON.parse(last('forward_reply').reply)).toEqual({ ok: { echo: { name: 'Kurt' } } })
    forward(2, 'nothing')
    await flush()
    expect(JSON.parse(last('forward_reply').reply)).toEqual({ ok: null })
    forward(3, 'refuse')
    await flush()
    expect(JSON.parse(last('forward_reply').reply)).toEqual({ refusal: { name: 'too_big', explanation: 'That is too big.', detail: { max: 3 } } })
    forward(4, 'bug')
    await flush()
    expect(last('forward_reply')).toEqual({ t: 'forward_reply', id: 4, reply: '{"failed":"crashed"}' })
    // The command failed; the plugin did not, so the host is told of no error.
    expect(sent.filter((m) => m.t === 'error')).toEqual([])
    forward(5, 'missing')
    expect(last('forward_reply')).toEqual({ t: 'forward_reply', id: 5, reply: '{"failed":"no_handler"}' })
    expect(sent.filter((m) => m.t === 'forward_reply').map((m) => (m as { id: number }).id)).toEqual([1, 2, 3, 4, 5])
  })

  it('refuses a refusal name that is not snake_case', () => {
    expect(() => new HewRefusal('Bad Name', 'x')).toThrow(TypeError)
  })

  it('stamps bus calls a handler makes with its forward, and aborts its signal on cancel without answering', async () => {
    const { rt, flush, last, sent } = setup()
    rt.receive(HELLO)
    let signal: AbortSignal | null = null
    rt.hew.commands.handle('count', async (_p, ctx) => {
      signal = ctx.signal
      ctx.progress(0.5, 'Counting')
      const scene = (await rt.hew.api.query.scene({})) as { tree: unknown[] }
      return { n: scene.tree.length }
    })
    rt.receive({ t: 'forward', id: 7, local: 'count', params: '{}', caller: '{}', timeout_ms: 1000 })
    await flush()
    expect(last('forward_progress')).toEqual({ t: 'forward_progress', id: 7, fraction: 0.5, label: 'Counting' })
    expect(last('bus').forward).toBe(7)
    rt.receive({ t: 'forward_cancel', id: 7 })
    expect(signal!.aborted).toBe(true)
    const before = sent.length
    const bus = last('bus')
    rt.receive({ t: 'bus', frame: JSON.stringify({ jsonrpc: '2.0', id: (JSON.parse(bus.frame) as { id: number }).id, result: { tree: [1, 2] } }) })
    await flush()
    // The host already answered a cancelled forward: nothing more is sent.
    expect(sent.slice(before).filter((m) => m.t === 'forward_reply')).toEqual([])
  })

  it('reports nothing when a handler fails after its caller gave up', async () => {
    const { rt, flush, sent } = setup()
    rt.receive(HELLO)
    rt.hew.commands.handle('wait', (_p, ctx) => new Promise((_r, reject) => ctx.signal.addEventListener('abort', () => reject(new Error('aborted')))))
    rt.receive({ t: 'forward', id: 3, local: 'wait', params: '{}', caller: '{}', timeout_ms: 1000 })
    await flush()
    const before = sent.length
    rt.receive({ t: 'forward_cancel', id: 3 })
    await flush()
    // Neither an answer nor an error: an error would stop the plugin.
    expect(sent.slice(before)).toEqual([])
  })

  it('transact sends one envelope and expects the generation of the last read', async () => {
    const { rt, flush, last, answerBus } = setup()
    rt.receive(HELLO)
    const read = rt.hew.api.query.scene({})
    answerBus({ tree: [], generation: 12 })
    await read
    void rt.hew.transact([{ method: 'hew.sketch.draw_rect', params: {} }], { label: 'Box' })
    await flush()
    const frame = JSON.parse(last('bus').frame) as { method: string; params: Record<string, unknown> }
    expect(frame.method).toBe('hew.doc.transact')
    expect(frame.params).toEqual({ commands: [{ method: 'hew.sketch.draw_rect', params: {} }], label: 'Box', expect_generation: 12 })
  })

  it('commit retries once when the document moved', async () => {
    const { rt, flush, last, answerBus } = setup()
    rt.receive(HELLO)
    const fn = vi.fn(() => [{ method: 'hew.tag.create', params: {} }])
    const done = rt.hew.commit(fn)
    for (const generation of [1, 2]) {
      await flush()
      answerBus({ tree: [], generation })
      await flush()
      const bus = last('bus')
      const id = (JSON.parse(bus.frame) as { id: unknown }).id
      expect((JSON.parse(bus.frame) as { params: { expect_generation: number } }).params.expect_generation).toBe(generation)
      rt.receive({
        t: 'bus',
        frame: JSON.stringify(
          generation === 1
            ? { jsonrpc: '2.0', id, error: { code: -32000, message: 'refused', data: { refusal: 'generation_moved', failed_index: 0, failed_method: 'hew.doc.transact', detail: null, explanation: 'moved' } } }
            : { jsonrpc: '2.0', id, result: { results: [{}], label: 'x' } },
        ),
      })
    }
    await expect(done).resolves.toEqual({ results: [{}], label: 'x' })
    expect(fn).toHaveBeenCalledTimes(2)
  })

  it('subscribes once per event name and delivers event frames', async () => {
    const { rt, sent } = setup()
    rt.receive(HELLO)
    const a = vi.fn()
    const b = vi.fn()
    rt.hew.events.on('document_changed', a)
    rt.hew.events.on('document_changed', b)
    const subscribes = sent.filter((m) => m.t === 'bus' && m.frame.includes('hew.event.subscribe'))
    expect(subscribes).toHaveLength(1)
    rt.receive({ t: 'bus', frame: '{"jsonrpc":"2.0","method":"hew.event.document_changed","params":{"generation":4}}' })
    expect(a).toHaveBeenCalledWith({ generation: 4 })
    expect(b).toHaveBeenCalledTimes(1)
  })

  it('asks for a file and resolves its bytes, or refuses a missing one', async () => {
    const { rt, last } = setup()
    rt.receive(HELLO)
    const p = rt.hew.assets.bytes('icon.svg')
    const ask = last('files')
    expect(ask.paths).toEqual(['icon.svg'])
    const bytes = new Uint8Array([1, 2]).buffer
    rt.receive({ t: 'files', id: ask.id, entries: [{ path: 'icon.svg', bytes }], missing: [] })
    expect(new Uint8Array(await p)).toEqual(new Uint8Array([1, 2]))
    const q = rt.hew.assets.bytes('nope.txt')
    rt.receive({ t: 'files', id: last('files').id, entries: [], missing: ['nope.txt'] })
    await expect(q).rejects.toMatchObject({ name: 'file_missing' })
  })

  it('round-trips storage as JSON text, and surfaces a quota refusal by name', async () => {
    const { rt, last } = setup()
    rt.receive(HELLO)
    const set = rt.hew.storage.set('count', { n: 2 })
    const s = last('storage')
    expect(s).toEqual({ t: 'storage', id: s.id, op: 'set', scope: 'plugin', key: 'count', value: '{"n":2}' })
    rt.receive({ t: 'storage_reply', id: s.id, ok: true })
    await set
    const get = rt.hew.storage.get('count')
    rt.receive({ t: 'storage_reply', id: last('storage').id, ok: true, value: '{"n":2}' })
    await expect(get).resolves.toEqual({ n: 2 })
    const missing = rt.hew.storage.get('none')
    rt.receive({ t: 'storage_reply', id: last('storage').id, ok: true, value: null })
    await expect(missing).resolves.toBeUndefined()
    const full = rt.hew.storage.set('big', 'x')
    rt.receive({ t: 'storage_reply', id: last('storage').id, ok: false, error: 'storage_quota' })
    await expect(full).rejects.toBeInstanceOf(HewRefusal)
    await expect(full).rejects.toMatchObject({ name: 'storage_quota' })
    await expect(rt.hew.storage.set('u', undefined)).rejects.toThrow(TypeError)
    const changed = vi.fn()
    rt.hew.storage.onChange(changed)
    rt.receive({ t: 'storage_changed', scope: 'plugin', keys: ['count'] })
    expect(changed).toHaveBeenCalledWith(['count'])
  })

  it('keeps document storage apart: its own scope on the wire, its own listeners, the document id and its changes', async () => {
    const { rt, last } = setup()
    rt.receive({ ...HELLO, document_id: null })
    expect(rt.hew.plugin?.documentId).toBeNull()
    const set = rt.hew.storage.document.set('k', [1])
    const s = last('storage')
    expect(s).toEqual({ t: 'storage', id: s.id, op: 'set', scope: 'document', key: 'k', value: '[1]', epoch: 0 })
    rt.receive({ t: 'storage_reply', id: s.id, scope: 'document', ok: true })
    await set
    await expect(rt.hew.storage.document.set('k'.repeat(257), 1)).rejects.toMatchObject({ name: 'storage_key_invalid' })
    const pluginChanged = vi.fn()
    const docChanged = vi.fn()
    rt.hew.storage.onChange(pluginChanged)
    rt.hew.storage.document.onChange(docChanged)
    rt.receive({ t: 'storage_changed', scope: 'document', keys: ['k'] })
    expect(docChanged).toHaveBeenCalledWith(['k'])
    expect(pluginChanged).not.toHaveBeenCalled()
    const seen: (string | null)[] = []
    rt.hew.lifecycle.on('document', (id) => seen.push(id))
    rt.receive({ t: 'document', document_id: '11111111-1111-4111-8111-111111111111', epoch: 1 })
    expect(rt.hew.plugin?.documentId).toBe('11111111-1111-4111-8111-111111111111')
    expect(seen).toEqual(['11111111-1111-4111-8111-111111111111'])
  })

  it('stamps document storage with the epoch it last heard, when the plugin made the call, and surfaces document_changed as a storage error', async () => {
    const { rt, sent, last, flush } = setup()
    // Made before hello: stamped with the epoch hello names.
    void rt.hew.storage.document.get('early')
    rt.receive({ ...HELLO, document_epoch: 4 })
    const early = sent.find((m) => m.t === 'storage') as Extract<RealmToHost, { t: 'storage' }>
    expect(early).toMatchObject({ key: 'early', scope: 'document', epoch: 4 })
    rt.receive({ t: 'storage_reply', id: early.id, scope: 'document', ok: true, value: null })
    // The plugin's own storage carries none.
    void rt.hew.storage.get('own')
    expect(last('storage')).not.toHaveProperty('epoch')
    rt.receive({ t: 'storage_reply', id: last('storage').id, scope: 'plugin', ok: true, value: null })
    await flush()
    // Calls past the open limit wait in the runtime; one made before the
    // document changed keeps the old epoch even when it is sent after.
    const keys = Array.from({ length: RUNTIME_LIMITS.storageOpen + 1 }, (_, i) => `k${i}`)
    const writes = keys.map((k) => rt.hew.storage.document.set(k, 1))
    const settled = Promise.allSettled(writes)
    rt.receive({ t: 'document', document_id: null, epoch: 5 })
    const after = rt.hew.storage.document.set('after', 1)
    const firstBatch = sent.filter((m) => m.t === 'storage' && m.key?.startsWith('k')) as Extract<RealmToHost, { t: 'storage' }>[]
    expect(firstBatch).toHaveLength(RUNTIME_LIMITS.storageOpen)
    expect(firstBatch.every((m) => m.epoch === 4)).toBe(true)
    for (const m of firstBatch) rt.receive({ t: 'storage_reply', id: m.id, scope: 'document', ok: false, error: 'document_changed' })
    let waited: Extract<RealmToHost, { t: 'storage' }> | undefined
    await vi.waitFor(() => {
      waited = sent.find((m) => m.t === 'storage' && m.key === `k${RUNTIME_LIMITS.storageOpen}`) as typeof waited
      expect(waited).toBeDefined()
    })
    expect(waited!.epoch).toBe(4)
    rt.receive({ t: 'storage_reply', id: waited!.id, scope: 'document', ok: false, error: 'document_changed' })
    await settled
    expect((sent.find((m) => m.t === 'storage' && m.key === 'after') as Extract<RealmToHost, { t: 'storage' }>).epoch).toBe(5)
    const refusal = await writes[0].catch((e: unknown) => e)
    expect(refusal).toBeInstanceOf(HewRefusal)
    expect(refusal).toMatchObject({ name: 'document_changed' })
    expect((refusal as HewRefusal).explanation).toMatch(/document changed/)
    void after
  })

  it('a document call made before hello that waits for a slot past a later document change keeps the epoch hello named', async () => {
    const { rt, sent } = setup()
    const keys = Array.from({ length: RUNTIME_LIMITS.storageOpen + 1 }, (_, i) => `k${i}`)
    const writes = Promise.allSettled(keys.map((k) => rt.hew.storage.document.set(k, 1)))
    rt.receive({ ...HELLO, document_epoch: 1 })
    rt.receive({ t: 'document', document_id: null, epoch: 2 })
    const firstBatch = sent.filter((m) => m.t === 'storage') as Extract<RealmToHost, { t: 'storage' }>[]
    expect(firstBatch).toHaveLength(RUNTIME_LIMITS.storageOpen)
    expect(firstBatch.every((m) => m.epoch === 1)).toBe(true)
    for (const m of firstBatch) rt.receive({ t: 'storage_reply', id: m.id, scope: 'document', ok: false, error: 'document_changed' })
    let waited: Extract<RealmToHost, { t: 'storage' }> | undefined
    await vi.waitFor(() => {
      waited = sent.find((m) => m.t === 'storage' && m.key === `k${RUNTIME_LIMITS.storageOpen}`) as typeof waited
      expect(waited).toBeDefined()
    })
    expect(waited!.epoch).toBe(1)
    rt.receive({ t: 'storage_reply', id: waited!.id, scope: 'document', ok: false, error: 'document_changed' })
    await writes
  })

  it('names a stored value with a lone surrogate storage_value_invalid', async () => {
    const { rt, last } = setup()
    rt.receive(HELLO)
    const set = rt.hew.storage.set('k', 'x')
    rt.receive({ t: 'storage_reply', id: last('storage').id, scope: 'plugin', ok: false, error: 'storage_value_invalid' })
    await expect(set).rejects.toMatchObject({ name: 'storage_value_invalid', explanation: expect.stringMatching(/surrogate/) })
  })

  it('mirrors the console, cut to size and rate-limited', () => {
    const { rt, sent, consoleSink, spies, setNow } = setup()
    rt.receive(HELLO)
    const original = spies.info
    ;(consoleSink as unknown as Console).info('started', { a: 1 }, 'x'.repeat(10_000))
    expect(original).toHaveBeenCalled()
    const first = sent.find((m) => m.t === 'console') as Extract<RealmToHost, { t: 'console' }>
    expect(first.level).toBe('info')
    expect(first.args[0]).toBe('started')
    expect(first.args[1]).toBe('{"a":1}')
    expect(first.args[2].length).toBeLessThanOrEqual(2_000)
    for (let i = 0; i < 500; i++) (consoleSink as unknown as Console).log(i)
    expect(sent.filter((m) => m.t === 'console').length).toBe(50)
    setNow(1_500)
    ;(consoleSink as unknown as Console).log('later')
    const tail = sent.filter((m) => m.t === 'console').slice(-2) as Extract<RealmToHost, { t: 'console' }>[]
    expect(tail[0].args[0]).toMatch(/dropped/)
    expect(tail[1].args[0]).toBe('later')
  })

  it('answers ping at once, and runs unload listeners before saying unloaded', () => {
    const { rt, sent } = setup()
    rt.receive({ t: 'ping', n: 3 })
    expect(sent).toEqual([{ t: 'pong', n: 3 }])
    rt.receive(HELLO)
    const fn = vi.fn()
    rt.hew.lifecycle.on('unload', fn)
    rt.receive({ t: 'unload', reason: 'disable' })
    expect(fn).toHaveBeenCalledWith('disable')
    expect(sent.at(-1)).toEqual({ t: 'unloaded' })
  })

  it('gives unload listeners the reason, and says unloaded only after the storage writes they made and the promise they returned', async () => {
    const { rt, sent, flush } = setup()
    rt.receive(HELLO)
    let finish: () => void = () => {}
    rt.hew.lifecycle.on('unload', (reason) => {
      void rt.hew.storage.set('bye', reason)
      return new Promise<void>((r) => (finish = r))
    })
    rt.receive({ t: 'unload', reason: 'idle' })
    const set = sent.find((m) => m.t === 'storage') as Extract<RealmToHost, { t: 'storage' }>
    expect(set).toMatchObject({ op: 'set', key: 'bye', value: '"idle"' })
    await flush()
    expect(sent.some((m) => m.t === 'unloaded')).toBe(false)
    finish()
    await flush()
    // The listener is done; the write is not answered yet.
    expect(sent.some((m) => m.t === 'unloaded')).toBe(false)
    rt.receive({ t: 'storage_reply', id: set.id, ok: true })
    await flush()
    await flush()
    expect(sent.at(-1)).toEqual({ t: 'unloaded' })
    // A second unload says nothing more.
    rt.receive({ t: 'unload', reason: 'idle' })
    expect(sent.filter((m) => m.t === 'unloaded')).toHaveLength(1)
  })

  it('says unloaded within its wait limit when a listener never finishes', async () => {
    vi.useFakeTimers()
    try {
      const { rt, sent } = setup()
      rt.receive(HELLO)
      rt.hew.lifecycle.on('unload', () => new Promise(() => {}))
      rt.receive({ t: 'unload', reason: 'idle' })
      await vi.advanceTimersByTimeAsync(1_499)
      expect(sent.some((m) => m.t === 'unloaded')).toBe(false)
      await vi.advanceTimersByTimeAsync(2)
      expect(sent.at(-1)).toEqual({ t: 'unloaded' })
    } finally {
      vi.useRealTimers()
    }
  })

  it('takes a wider grant: hew.plugin.grant changes, grant listeners run, and refused events are asked for again', async () => {
    const { rt, sent, flush, last, answerBus } = setup()
    rt.receive(HELLO)
    const grants: unknown[] = []
    rt.hew.lifecycle.on('grant', (g) => grants.push(g))
    const heard: unknown[] = []
    rt.hew.events.on('selection_changed', (p) => heard.push(p))
    expect(JSON.parse(last('bus').frame)).toMatchObject({ method: 'hew.event.subscribe', params: { events: ['selection_changed'] } })
    answerBus({ subscribed: [], denied: ['selection_changed'] })
    await flush()
    const before = sent.filter((m) => m.t === 'bus').length
    rt.receive({ t: 'grant', grant: '{"plugin":"com.example.hello","permissions":["model.read","view"]}' })
    expect(rt.hew.plugin?.grant).toEqual({ plugin: 'com.example.hello', permissions: ['model.read', 'view'] })
    expect(grants).toEqual([{ plugin: 'com.example.hello', permissions: ['model.read', 'view'] }])
    const again = sent.filter((m) => m.t === 'bus')
    expect(again).toHaveLength(before + 1)
    expect(JSON.parse(last('bus').frame)).toMatchObject({ method: 'hew.event.subscribe', params: { events: ['selection_changed'] } })
    answerBus({ subscribed: ['selection_changed'], denied: [] })
    await flush()
    // Granted now: another widening asks for nothing more.
    rt.receive({ t: 'grant', grant: '{"plugin":"com.example.hello","permissions":["model.read","view","model.write"]}' })
    expect(sent.filter((m) => m.t === 'bus')).toHaveLength(before + 1)
    rt.receive({ t: 'bus', frame: '{"jsonrpc":"2.0","method":"hew.event.selection_changed","params":{"n":1}}' })
    expect(heard).toEqual([{ n: 1 }])
  })

  describe('what a well-behaved plugin can ask for never trips a host limit', () => {
    it('refuses a storage key over 256 UTF-8 bytes by name, before sending it', async () => {
      const { rt, sent } = setup()
      rt.receive(HELLO)
      const storageSent = () => sent.filter((m) => m.t === 'storage').length
      void rt.hew.storage.set('k'.repeat(256), 1)
      void rt.hew.storage.set('\u00e9'.repeat(128), 1)
      void rt.hew.storage.set('\u{1F600}'.repeat(64), 1)
      expect(storageSent()).toBe(3)
      for (const key of ['k'.repeat(257), '\u00e9'.repeat(129), '\u{1F600}'.repeat(65)]) {
        await expect(rt.hew.storage.set(key, 1)).rejects.toMatchObject({ name: 'storage_key_invalid' })
        await expect(rt.hew.storage.get(key)).rejects.toBeInstanceOf(HewRefusal)
        await expect(rt.hew.storage.delete(key)).rejects.toMatchObject({ name: 'storage_key_invalid' })
      }
      await expect(rt.hew.storage.set('', 1)).rejects.toThrow(TypeError)
      // A surrogate without its pair is no text a store can keep.
      for (const key of ['\ud800', 'a\udc00b', 'x\ud83d']) {
        await expect(rt.hew.storage.set(key, 1)).rejects.toMatchObject({ name: 'storage_key_invalid' })
        await expect(rt.hew.storage.get(key)).rejects.toMatchObject({ name: 'storage_key_invalid' })
      }
      expect(storageSent()).toBe(3)
    })

    it('refuses a stored value over 1,000,000 characters of JSON by name, before sending it', async () => {
      const { rt, sent } = setup()
      rt.receive(HELLO)
      // Two quote characters make it exactly 1,000,000.
      void rt.hew.storage.set('k'.repeat(256), 'x'.repeat(999_998))
      await expect(rt.hew.storage.set('k', 'x'.repeat(999_999))).rejects.toMatchObject({ name: 'storage_value_too_large' })
      await expect(rt.hew.storage.set('k', 'x'.repeat(1_100_000))).rejects.toBeInstanceOf(HewRefusal)
      // The one that went out fits the host's message limit (setup checks every message).
      expect(sent.filter((m) => m.t === 'storage')).toHaveLength(1)
    })

    it('keeps at most 32 storage requests and 8 file requests open, and sends the rest as answers come', () => {
      const { rt, sent, last } = setup()
      rt.receive(HELLO)
      for (let i = 0; i < 100; i++) void rt.hew.storage.set(`k${i}`, i)
      for (let i = 0; i < 20; i++) rt.hew.assets.bytes(`f${i}.txt`).catch(() => {})
      const storageMsgs = () => sent.filter((m) => m.t === 'storage') as Extract<RealmToHost, { t: 'storage' }>[]
      const fileMsgs = () => sent.filter((m) => m.t === 'files')
      expect(storageMsgs()).toHaveLength(32)
      expect(fileMsgs()).toHaveLength(8)
      rt.receive({ t: 'storage_reply', id: storageMsgs()[0].id, ok: true })
      rt.receive({ t: 'files', id: last('files').id, entries: [], missing: ['f7.txt'] })
      return new Promise<void>((done) =>
        setTimeout(() => {
          expect(storageMsgs()).toHaveLength(33)
          expect(storageMsgs().at(-1)!.key).toBe('k32')
          expect(fileMsgs()).toHaveLength(9)
          done()
        }, 0),
      )
    })

    it('refuses a package path longer than the host reads, before sending it', async () => {
      const { rt, sent } = setup()
      rt.receive(HELLO)
      await expect(rt.hew.assets.bytes('a/'.repeat(600))).rejects.toMatchObject({ name: 'file_missing' })
      expect(sent.filter((m) => m.t === 'files')).toEqual([])
    })

    it("cuts a refusal's explanation to what the host accepts", async () => {
      const { rt, flush, last } = setup()
      rt.receive(HELLO)
      rt.hew.commands.handle('long', () => {
        throw new HewRefusal('too_long', 'x'.repeat(10_000))
      })
      rt.receive({ t: 'forward', id: 1, local: 'long', params: '{}', caller: '{}', timeout_ms: 1000 })
      await flush()
      const reply = JSON.parse(last('forward_reply').reply) as { refusal: { explanation: string } }
      expect(reply.refusal.explanation.length).toBe(2_000)
      expect(readForwardReply(last('forward_reply').reply)).not.toBeNull()
    })

    it('rejects a bus request too large to send instead of sending it', async () => {
      const { rt, sent } = setup()
      rt.receive(HELLO)
      const before = sent.length
      await expect(rt.hew.transact([{ method: 'hew.tag.create', params: { path: 'x'.repeat(1_000_001) } }])).rejects.toThrow(RangeError)
      expect(sent.length).toBe(before)
    })
  })
})

// ----------------------------------------------------- files and clipboard

/** The hand-written wrappers (CB-SURFACE-CONTRACT.md 8.3). */
interface Wrappers {
  files: {
    saveTarget(opts: { suggested_name: string; formats: string[] }): Promise<unknown>
    write(token: string, data: unknown): Promise<unknown>
    open(opts: { formats: string[]; multiple?: boolean }): Promise<unknown>
  }
  clipboard: { readText(): Promise<unknown>; writeText(text: unknown): Promise<unknown> }
}

interface Sent {
  t: string
  forward?: number
  frame: string
  bytes?: ArrayBuffer
}

describe('the SDK runtime, files and the clipboard', () => {
  beforeEach((ctx) => requiresPreview(ctx, 'plugins'))

  /** A runtime whose port moves what it is told to transfer, as a real one. */
  function start() {
    const posted: { message: Sent; transfer: Transferable[] }[] = []
    const rt = createRuntime({
      post: (message: unknown, transfer: Transferable[] = []) => {
        const copy = structuredClone(message, { transfer }) as Sent
        const checked = checkRealmMessage(copy)
        if (!checked.ok) throw new Error(`the runtime sent something the host refuses: ${checked.reason}`)
        posted.push({ message: copy, transfer })
      },
      console: { log: () => {}, info: () => {}, warn: () => {}, error: () => {} },
      now: () => 0,
    })
    rt.receive(HELLO)
    const hew = rt.hew as unknown as Wrappers
    const last = (): { message: Sent; transfer: Transferable[] } => posted[posted.length - 1]
    const request = () => JSON.parse(last().message.frame) as { id: unknown; method: string; params: unknown }
    const reply = (body: object, id: unknown = request().id): void => rt.receive({ t: 'bus', frame: JSON.stringify({ jsonrpc: '2.0', id, ...body }) })
    const refuse = (name: string): void => reply({ error: { code: -32000, message: 'refused', data: { refusal: name, explanation: 'No.' } } })
    const sentText = (): string => new TextDecoder().decode(last().message.bytes)
    return { rt, hew, posted, last, request, reply, refuse, sentText }
  }

  it('asks for a target with the names the plugin gave, as an ordinary request', async () => {
    const t = start()
    const done = t.hew.files.saveTarget({ suggested_name: 'a.csv', formats: ['csv'] })
    expect(t.last().message.t).toBe('bus')
    expect(t.request()).toMatchObject({ method: 'hew.files.save_target', params: { suggested_name: 'a.csv', formats: ['csv'] } })
    t.reply({ result: { cancelled: false, token: 'tok', format_id: 'csv' } })
    expect(await done).toEqual({ cancelled: false, token: 'tok', format_id: 'csv' })
  })

  it('writes an ArrayBuffer by transferring it, with only the token in the frame', async () => {
    const t = start()
    const data = new TextEncoder().encode('a,b').buffer as ArrayBuffer
    const done = t.hew.files.write('tok', data)
    expect(data.byteLength, 'the buffer is gone from the plugin').toBe(0)
    expect(t.last().message.t).toBe('bus_bytes')
    expect(t.last().transfer).toEqual([data])
    expect(t.request()).toMatchObject({ method: 'hew.files.write', params: { token: 'tok' } })
    expect(Object.keys(t.request().params as object)).toEqual(['token'])
    expect(t.sentText()).toBe('a,b')
    t.reply({ result: { saved: true } })
    expect(await done).toEqual({ saved: true })
  })

  it("copies a view's own range, leaving the plugin's buffer whole", async () => {
    const t = start()
    const whole = new TextEncoder().encode('0123456789')
    void t.hew.files.write('tok', whole.subarray(2, 6))
    expect(t.sentText()).toBe('2345')
    expect(whole.byteLength).toBe(10)
    void t.hew.files.write('tok', new DataView(whole.buffer, 7, 3))
    expect(t.sentText()).toBe('789')
    expect(whole.byteLength).toBe(10)
  })

  it('encodes text as UTF-8, for a file and for the clipboard', async () => {
    const t = start()
    void t.hew.files.write('tok', 'h\u00e9 \u20ac')
    expect(t.sentText()).toBe('h\u00e9 \u20ac')
    const done = t.hew.clipboard.writeText('a\tb \u{1F600}')
    expect(t.last().message.t).toBe('bus_bytes')
    expect(t.request()).toMatchObject({ method: 'hew.clipboard.write_text', params: {} })
    expect(t.sentText()).toBe('a\tb \u{1F600}')
    t.reply({ result: {} })
    expect(await done).toBeUndefined()
  })

  it('rejects data it cannot send, without sending', async () => {
    const t = start()
    const before = t.posted.length
    for (const data of [null, 7, {}, [1, 2], undefined]) await expect(t.hew.files.write('tok', data), String(data)).rejects.toThrow(TypeError)
    await expect(t.hew.clipboard.writeText(7)).rejects.toThrow(TypeError)
    expect(t.posted).toHaveLength(before)
  })

  it('names the forward a handler writes in', async () => {
    const t = start()
    t.rt.hew.commands.handle('save', async () => {
      await t.hew.files.write('tok', 'a')
      return null
    })
    t.rt.receive({ t: 'forward', id: 9, local: 'save', params: '{}', caller: '{}', timeout_ms: 1_000 })
    await vi.waitFor(() => expect(t.posted.some((p) => p.message.t === 'bus_bytes')).toBe(true))
    expect(t.posted.find((p) => p.message.t === 'bus_bytes')!.message.forward).toBe(9)
  })

  it('reads the clipboard as a string', async () => {
    const t = start()
    const done = t.hew.clipboard.readText()
    expect(t.request()).toMatchObject({ method: 'hew.clipboard.read_text', params: {} })
    t.reply({ result: { text: 'held' } })
    expect(await done).toBe('held')
  })

  it("answers open with each file's bytes in place of its buffer index", async () => {
    const t = start()
    const done = t.hew.files.open({ formats: ['csv'], multiple: true })
    expect(t.request()).toMatchObject({ method: 'hew.files.open', params: { formats: ['csv'], multiple: true } })
    const a = new TextEncoder().encode('one').buffer
    const b = new TextEncoder().encode('two').buffer
    const files = [
      { name: 'b.csv', format_id: 'csv', buffer: 1 },
      { name: 'a.csv', format_id: 'csv', buffer: 0 },
    ]
    t.rt.receive({ t: 'bus_bytes', frame: JSON.stringify({ jsonrpc: '2.0', id: t.request().id, result: { cancelled: false, files } }), buffers: [a, b] })
    expect(await done).toEqual({
      cancelled: false,
      files: [
        { name: 'b.csv', format_id: 'csv', bytes: b },
        { name: 'a.csv', format_id: 'csv', bytes: a },
      ],
    })
  })

  it('answers a cancelled open as it came', async () => {
    const t = start()
    const done = t.hew.files.open({ formats: ['csv'] })
    t.reply({ result: { cancelled: true } })
    expect(await done).toEqual({ cancelled: true })
  })

  it('rejects every wrapper with a HewRefusal of the refusal Hew answered', async () => {
    const t = start()
    for (const run of [
      () => t.hew.files.saveTarget({ suggested_name: 'a', formats: ['csv'] }),
      () => t.hew.files.write('tok', 'a'),
      () => t.hew.files.open({ formats: ['csv'] }),
      () => t.hew.clipboard.readText(),
      () => t.hew.clipboard.writeText('a'),
    ]) {
      const done = run()
      t.refuse('files_token_invalid')
      const failed = (await done.catch((e: unknown) => e)) as HewRefusal
      expect(failed).toBeInstanceOf(HewRefusal)
      expect(failed.name).toBe('files_token_invalid')
      expect(failed.explanation).toBe('No.')
    }
  })
})
