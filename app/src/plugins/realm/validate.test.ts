import { beforeEach, describe, expect, it, vi } from 'vitest'
import { requiresPreview } from '../../test/requiresPreview'
import { REALM_TO_HOST_TYPES, RUNTIME_LIMITS } from '../../../../sdk/plugin/src/protocol'
import { checkBootMessage, checkRealmMessage, checkSurfaceMessage, LIMITS, RateMeter } from './validate'

const ok = (data: unknown) => {
  const r = checkRealmMessage(data)
  if (!r.ok) throw new Error(`refused: ${r.reason}`)
  return r
}
const refused = (data: unknown): string => {
  const r = checkRealmMessage(data)
  if (r.ok) throw new Error(`accepted ${JSON.stringify(data)}`)
  return r.reason
}

describe('checkRealmMessage', () => {
  beforeEach((ctx) => requiresPreview(ctx, 'plugins'))

  it('accepts every message the protocol defines, in its documented shape', () => {
    const samples: Record<(typeof REALM_TO_HOST_TYPES)[number], unknown> = {
      hello_ack: { t: 'hello_ack' },
      bus: { t: 'bus', forward: 3, frame: '{"jsonrpc":"2.0","id":1,"method":"hew.query.scene","params":{}}' },
      forward_reply: { t: 'forward_reply', id: 3, reply: '{"ok":{}}' },
      forward_progress: { t: 'forward_progress', id: 3, fraction: 0.5, label: 'Halfway' },
      storage: { t: 'storage', id: 1, op: 'set', key: 'k', value: '1' },
      files: { t: 'files', id: 2, paths: ['icon.svg'] },
      console: { t: 'console', level: 'info', args: ['started'], at: 1 },
      pong: { t: 'pong', n: 4 },
      unloaded: { t: 'unloaded' },
      error: { t: 'error', message: 'TypeError: x', stack: 'at y' },
      bus_bytes: { t: 'bus_bytes', forward: 3, frame: '{"jsonrpc":"2.0","id":2,"method":"hew.files.write","params":{"token":"a"}}', bytes: new ArrayBuffer(4) },
    }
    for (const t of REALM_TO_HOST_TYPES) expect(ok(samples[t]).msg.t).toBe(t)
  })

  it('measures a message as the sum of its text fields', () => {
    expect(ok({ t: 'bus', frame: 'abcd' }).size).toBe(4)
    expect(ok({ t: 'storage', id: 1, op: 'set', key: 'ab', value: 'cde' }).size).toBe(5)
    expect(ok({ t: 'console', level: 'log', args: ['a', 'bc'], at: 0 }).size).toBe(3)
    expect(ok({ t: 'error', message: 'ab', stack: 'c' }).size).toBe(3)
  })

  it('refuses anything that is not a plain object with a known type', () => {
    for (const bad of [null, undefined, 1, 'bus', [], new ArrayBuffer(4), new Uint8Array(2), { t: 'nope' }, { t: 7 }, {}]) {
      expect(checkRealmMessage(bad).ok, String(bad)).toBe(false)
    }
    expect(refused({ t: 'toString' })).toBe('unknown message type')
    expect(refused({ t: '__proto__' })).toBe('unknown message type')
  })

  it('refuses extra fields, wrong types and out-of-range numbers', () => {
    expect(refused({ t: 'hello_ack', x: 1 })).toMatch(/too many fields|unknown field/)
    expect(refused({ t: 'bus', frame: 'x', extra: 1 })).toMatch(/unknown field/)
    expect(refused({ t: 'bus', frame: 1 })).toMatch(/frame is not a string/)
    expect(refused({ t: 'bus', frame: '' })).toMatch(/empty/)
    expect(refused({ t: 'bus', frame: 'x', forward: -1 })).toMatch(/non-negative integer/)
    expect(refused({ t: 'bus', frame: 'x', forward: 1.5 })).toMatch(/non-negative integer/)
    expect(refused({ t: 'bus', frame: 'x', forward: '1' })).toMatch(/non-negative integer/)
    expect(refused({ t: 'forward_reply', id: 1, reply: { ok: 1 } })).toMatch(/reply is not a string/)
    expect(refused({ t: 'forward_progress', id: 1, fraction: 2 })).toMatch(/fraction/)
    expect(refused({ t: 'forward_progress', id: 1, fraction: Number.NaN })).toMatch(/fraction/)
    expect(refused({ t: 'pong', n: Number.MAX_SAFE_INTEGER + 2 })).toMatch(/non-negative integer/)
    expect(refused({ t: 'console', level: 'debug', args: [], at: 0 })).toMatch(/console level/)
    expect(refused({ t: 'console', level: 'log', args: [{}], at: 0 })).toMatch(/short text/)
    expect(refused({ t: 'console', level: 'log', args: 'x', at: 0 })).toMatch(/not a list/)
    expect(refused({ t: 'console', level: 'log', args: [], at: Infinity })).toMatch(/time/)
  })

  it('requires a document epoch on document storage, an integer in range, and refuses one on the plugin\'s own', () => {
    expect(ok({ t: 'storage', id: 1, op: 'set', scope: 'document', key: 'k', value: '1', epoch: 7 }).msg).toMatchObject({ scope: 'document', epoch: 7 })
    expect(ok({ t: 'storage', id: 1, op: 'get', scope: 'document', key: 'k', epoch: Number.MAX_SAFE_INTEGER }).msg).toMatchObject({ epoch: Number.MAX_SAFE_INTEGER })
    expect(refused({ t: 'storage', id: 1, op: 'list', scope: 'document' })).toMatch(/needs epoch/)
    for (const epoch of [-1, 1.5, '1', null, Number.NaN, Number.MAX_SAFE_INTEGER + 2, [1]]) {
      expect(refused({ t: 'storage', id: 1, op: 'list', scope: 'document', epoch }), String(epoch)).toMatch(/epoch is not a non-negative integer/)
    }
    expect(refused({ t: 'storage', id: 1, op: 'list', scope: 'plugin', epoch: 0 })).toMatch(/takes no epoch/)
    expect(refused({ t: 'storage', id: 1, op: 'list', epoch: 0 })).toMatch(/takes no epoch/)
    // Seven fields at most: the epoch is counted among them.
    expect(ok({ t: 'storage', id: 1, op: 'set', scope: 'document', key: 'k', value: 'v', epoch: 0 }).size).toBe(2)
  })

  it('holds each storage operation to its own fields', () => {
    expect(ok({ t: 'storage', id: 1, op: 'get', key: 'k' }).msg).toEqual({ t: 'storage', id: 1, op: 'get', scope: 'plugin', key: 'k' })
    expect(ok({ t: 'storage', id: 1, op: 'list' }).msg).toEqual({ t: 'storage', id: 1, op: 'list', scope: 'plugin' })
    // A scope, when given, is one of the two; absent is the plugin's own.
    expect(ok({ t: 'storage', id: 1, op: 'list', scope: 'document', epoch: 0 }).msg).toEqual({ t: 'storage', id: 1, op: 'list', scope: 'document', epoch: 0 })
    expect(ok({ t: 'storage', id: 1, op: 'list', scope: 'plugin' }).msg).toEqual({ t: 'storage', id: 1, op: 'list', scope: 'plugin' })
    for (const scope of ['window', '', 1, null, ['document']]) {
      expect(refused({ t: 'storage', id: 1, op: 'list', scope })).toMatch(/unknown storage scope/)
    }
    expect(refused({ t: 'storage', id: 1, op: 'get' })).toMatch(/needs key/)
    expect(refused({ t: 'storage', id: 1, op: 'set', key: 'k' })).toMatch(/needs value/)
    expect(refused({ t: 'storage', id: 1, op: 'get', key: 'k', value: 'v' })).toMatch(/takes no value/)
    expect(refused({ t: 'storage', id: 1, op: 'list', key: 'k' })).toMatch(/takes no key/)
    expect(refused({ t: 'storage', id: 1, op: 'drop', key: 'k' })).toMatch(/unknown storage operation/)
    expect(refused({ t: 'storage', id: 1, op: 'get', key: '' })).toMatch(/empty/)
    expect(refused({ t: 'storage', id: 1, op: 'get', key: 'k'.repeat(LIMITS.storageKeyBytes + 1) })).toMatch(/longer/)
    // A surrogate without its pair, as the SDK refuses it before sending.
    expect(refused({ t: 'storage', id: 1, op: 'set', key: '\ud800', value: '1' })).toMatch(/not well-formed/)
    expect(refused({ t: 'storage', id: 1, op: 'get', key: 'a\udc00' })).toMatch(/not well-formed/)
    expect(ok({ t: 'storage', id: 1, op: 'get', key: 'a\u{1F600}' }).ok).toBe(true)
    // The cap is 256 UTF-8 bytes, however many characters that is.
    expect(ok({ t: 'storage', id: 1, op: 'get', key: 'k'.repeat(256) }).ok).toBe(true)
    expect(ok({ t: 'storage', id: 1, op: 'get', key: '\u00e9'.repeat(128) }).ok).toBe(true)
    expect(ok({ t: 'storage', id: 1, op: 'get', key: '\u{1F600}'.repeat(64) }).ok).toBe(true)
    expect(refused({ t: 'storage', id: 1, op: 'get', key: '\u00e9'.repeat(129) })).toMatch(/longer than 256 bytes/)
    expect(refused({ t: 'storage', id: 1, op: 'get', key: '\u20ac'.repeat(86) })).toMatch(/longer than 256 bytes/)
    expect(refused({ t: 'storage', id: 1, op: 'get', key: '\u{1F600}'.repeat(65) })).toMatch(/longer than 256 bytes/)
    // A stored value crosses as text: an object is refused.
    expect(refused({ t: 'storage', id: 1, op: 'set', key: 'k', value: { a: 1 } })).toMatch(/not a string/)
  })

  it('caps list lengths before reading their entries', () => {
    const args = new Array(LIMITS.consoleArgs + 1).fill('x')
    expect(refused({ t: 'console', level: 'log', args, at: 0 })).toMatch(/more than/)
    expect(refused({ t: 'files', id: 1, paths: [] })).toMatch(/empty/)
    expect(refused({ t: 'files', id: 1, paths: new Array(LIMITS.filesPerRequest + 1).fill('a') })).toMatch(/more than/)
    // A list with a huge declared length and nothing in it costs nothing.
    const sparse: string[] = []
    sparse.length = 1_000_000
    expect(refused({ t: 'console', level: 'log', args: sparse, at: 0 })).toMatch(/more than/)
  })

  it('refuses a message over 1 MiB of text, and a field over its own cap', () => {
    expect(ok({ t: 'bus', frame: 'x'.repeat(LIMITS.messageChars) }).size).toBe(LIMITS.messageChars)
    expect(refused({ t: 'bus', frame: 'x'.repeat(LIMITS.messageChars + 1) })).toMatch(/longer/)
    expect(refused({ t: 'storage', id: 1, op: 'set', key: 'kk', value: 'x'.repeat(LIMITS.messageChars - 1) })).toBe('message too large')
    expect(refused({ t: 'error', message: 'x'.repeat(LIMITS.errorMessageChars + 1) })).toMatch(/longer/)
  })

  it('never throws, whatever it is given', () => {
    const weird = Object.create(null) as Record<string, unknown>
    weird.t = 'bus'
    weird.frame = 'x'
    expect(() => checkRealmMessage(weird)).not.toThrow()
    const getter = { t: 'bus', get frame(): string { throw new Error('boom') } }
    expect(() => checkRealmMessage(getter)).not.toThrow()
    expect(checkRealmMessage(getter).ok).toBe(false)
  })

  it("keeps the runtime's own cuts inside the host's limits", () => {
    expect(RUNTIME_LIMITS.consoleArgs).toBeLessThanOrEqual(LIMITS.consoleArgs)
    expect(RUNTIME_LIMITS.consoleArgChars).toBeLessThanOrEqual(LIMITS.consoleArgChars)
    expect(RUNTIME_LIMITS.errorMessageChars).toBeLessThanOrEqual(LIMITS.errorMessageChars)
    expect(RUNTIME_LIMITS.errorStackChars).toBeLessThanOrEqual(LIMITS.errorStackChars)
    expect(RUNTIME_LIMITS.progressLabelChars).toBeLessThanOrEqual(LIMITS.progressLabelChars)
    expect(RUNTIME_LIMITS.frameChars).toBeLessThanOrEqual(LIMITS.messageChars)
    expect(RUNTIME_LIMITS.storageKeyBytes).toBe(LIMITS.storageKeyBytes)
    // A set carries a key (at most 256 characters) and a value: always inside one message.
    expect(RUNTIME_LIMITS.storageKeyBytes + RUNTIME_LIMITS.storageValueChars).toBeLessThanOrEqual(LIMITS.messageChars)
    expect(RUNTIME_LIMITS.pathChars).toBeLessThanOrEqual(LIMITS.pathChars)
    expect(RUNTIME_LIMITS.refusalExplanationChars).toBeLessThanOrEqual(2_000)
    expect(RUNTIME_LIMITS.consolePerSecond).toBeLessThan(LIMITS.messagesPerSecond)
  })
})

describe('checkRealmMessage, the byte channel (CB-SURFACE-CONTRACT.md 8)', () => {
  beforeEach((ctx) => requiresPreview(ctx, 'plugins'))

  const frame = '{"jsonrpc":"2.0","id":1,"method":"hew.files.write","params":{"token":"a"}}'
  const msg = (over: Record<string, unknown> = {}): Record<string, unknown> => ({ t: 'bus_bytes', frame, bytes: new ArrayBuffer(8), ...over })

  it('accepts bytes beside a frame, with or without a forward, and an empty buffer', () => {
    const bytes = new ArrayBuffer(8)
    const plain = ok({ t: 'bus_bytes', frame, bytes })
    expect(plain.msg).toEqual({ t: 'bus_bytes', frame, bytes })
    // The very buffer the realm sent, not a copy of it.
    expect((plain.msg as unknown as { bytes: ArrayBuffer }).bytes).toBe(bytes)
    expect(ok(msg({ forward: 0 })).msg).toMatchObject({ t: 'bus_bytes', forward: 0 })
    ok(msg({ bytes: new ArrayBuffer(0) }))
  })

  it('counts only the frame as text: the buffer has its own count', () => {
    expect(ok(msg({ bytes: new ArrayBuffer(5 << 20) })).size).toBe(frame.length)
  })

  it('holds the frame to 1 to 65,536 characters', () => {
    expect(ok(msg({ frame: 'x'.repeat(65_536) })).size).toBe(65_536)
    expect(refused(msg({ frame: 'x'.repeat(65_537) }))).toMatch(/frame is longer than/)
    expect(refused(msg({ frame: '' }))).toMatch(/empty/)
    expect(refused(msg({ frame: 1 }))).toMatch(/frame is not a string/)
    expect(refused({ t: 'bus_bytes', bytes: new ArrayBuffer(1) })).toMatch(/frame is not a string/)
  })

  it('takes one ArrayBuffer and nothing that looks like one', () => {
    const lookalike = { byteLength: 4 }
    const others: [string, unknown][] = [
      ['a view', new Uint8Array(4)],
      ['a DataView', new DataView(new ArrayBuffer(4))],
      ['a string', 'abcd'],
      ['null', null],
      ['a list of buffers', [new ArrayBuffer(1)]],
      ['a plain object with a byteLength', lookalike],
      ['a number', 4],
    ]
    if (typeof SharedArrayBuffer !== 'undefined') others.push(['a shared buffer', new SharedArrayBuffer(4)])
    for (const [name, bytes] of others) expect(refused(msg({ bytes })), name).toMatch(/bytes is not an ArrayBuffer/)
    expect(refused({ t: 'bus_bytes', frame })).toMatch(/bytes is not an ArrayBuffer/)
  })

  it('refuses a second buffer, any other field, and a bad forward', () => {
    expect(refused(msg({ more: new ArrayBuffer(1) }))).toMatch(/unknown field|too many fields/)
    expect(refused(msg({ forward: 1, buffers: [] }))).toMatch(/unknown field|too many fields/)
    expect(refused(msg({ forward: -1 }))).toMatch(/non-negative integer/)
    expect(refused(msg({ forward: '1' }))).toMatch(/non-negative integer/)
  })

  it('takes a buffer of 256 MiB and refuses one byte more', () => {
    ok(msg({ bytes: new ArrayBuffer(LIMITS.transferBytes) }))
    expect(refused(msg({ bytes: new ArrayBuffer(LIMITS.transferBytes + 1) }))).toMatch(/bytes is longer than/)
  })

  it('never stringifies, decodes or copies what it measures', () => {
    const stringify = vi.spyOn(JSON, 'stringify')
    const decode = vi.spyOn(TextDecoder.prototype, 'decode')
    const slice = vi.spyOn(ArrayBuffer.prototype, 'slice')
    try {
      expect(checkRealmMessage(msg({ bytes: new ArrayBuffer(32 << 20) })).ok).toBe(true)
      expect(stringify).not.toHaveBeenCalled()
      expect(decode).not.toHaveBeenCalled()
      expect(slice).not.toHaveBeenCalled()
    } finally {
      stringify.mockRestore()
      decode.mockRestore()
      slice.mockRestore()
    }
  })

  it('is one a boot script and a window may not send', () => {
    expect(checkBootMessage(msg()).ok).toBe(false)
    expect(checkSurfaceMessage(msg()).ok).toBe(false)
  })

  it('has a byte budget of 256 MiB in a rolling second', () => {
    let now = 0
    const bytes = (LIMITS as unknown as { bytesPerSecond: number }).bytesPerSecond
    expect(bytes).toBe(256 << 20)
    const meter = new RateMeter(() => now, LIMITS.messagesPerSecond, bytes)
    for (let i = 0; i < 4; i++) expect(meter.add(64 << 20)).toBeNull()
    now = 999
    expect(meter.add(1)).not.toBeNull()
    now = 2_000
    expect(meter.add(bytes)).toBeNull()
  })
})

describe('checkBootMessage', () => {
  beforeEach((ctx) => requiresPreview(ctx, 'plugins'))

  it('accepts booted and a short error, and nothing else', () => {
    expect(checkBootMessage({ t: 'booted' }).ok).toBe(true)
    expect(checkBootMessage({ t: 'error', message: 'x' }).ok).toBe(true)
    expect(checkBootMessage({ t: 'booted', x: 1 }).ok).toBe(false)
    expect(checkBootMessage({ t: 'bus', frame: 'x' }).ok).toBe(false)
    expect(checkBootMessage({ t: 'error', message: 'x'.repeat(LIMITS.errorMessageChars + 1) }).ok).toBe(false)
  })
})

describe('RateMeter', () => {
  beforeEach((ctx) => requiresPreview(ctx, 'plugins'))

  it('allows 1,000 messages in a second and refuses the next one', () => {
    let now = 0
    const meter = new RateMeter(() => now)
    for (let i = 0; i < LIMITS.messagesPerSecond; i++) expect(meter.add(1)).toBeNull()
    expect(meter.add(1)).toMatch(/messages/)
  })

  it('counts over a rolling second, not a fixed one', () => {
    let now = 0
    const meter = new RateMeter(() => now, 10, 1_000_000)
    for (let i = 0; i < 10; i++) {
      now = 500 + i * 10
      expect(meter.add(1)).toBeNull()
    }
    now = 1_200 // the first ones are still inside the last second
    expect(meter.add(1)).toMatch(/messages/)
    now = 2_000
    expect(new RateMeter(() => now, 10, 1_000_000).add(1)).toBeNull()
  })

  it('lets a steady sender through for long', () => {
    let now = 0
    const meter = new RateMeter(() => now, 10, 1_000_000)
    for (let i = 0; i < 10_000; i++) {
      now += 150
      expect(meter.add(100)).toBeNull()
    }
  })

  it('refuses more than the text budget in a second', () => {
    let now = 0
    const meter = new RateMeter(() => now)
    expect(meter.add(LIMITS.charsPerSecond - 10)).toBeNull()
    now = 999
    expect(meter.add(11)).toMatch(/text/)
  })
})

describe('checkSurfaceMessage (CB-SURFACE-CONTRACT.md 5.2)', () => {
  beforeEach((ctx) => requiresPreview(ctx, 'plugins'))

  const key = { t: 'key_forward', key: 'r', code: 'KeyR', keyCode: 82, alt: false, ctrl: false, meta: false, shift: false, repeat: false, isComposing: false }
  const url = (n: number): string => 'https://a/'.padEnd(n, 'a')
  const paths = (n: number, chars = 4): string[] => Array.from({ length: n }, () => 'p'.repeat(chars))

  /** Each message, with the size the host meters: the sum of its strings. */
  const good: [string, Record<string, unknown>, number][] = [
    ['files', { t: 'files', id: 0, paths: ['ab', 'cde'] }, 5],
    ['files at 16 paths of 1,024', { t: 'files', id: 1, paths: paths(16, 1_024) }, 16 * 1_024],
    ['ready', { t: 'ready' }, 0],
    ['start_failed, empty', { t: 'start_failed', message: '' }, 0],
    ['start_failed at 2,000', { t: 'start_failed', message: 'm'.repeat(2_000) }, 2_000],
    ['error, no stack', { t: 'error', message: '' }, 0],
    ['error at both caps', { t: 'error', message: 'm'.repeat(4_096), stack: 's'.repeat(16_384) }, 20_480],
    ['user_activation pointer', { t: 'user_activation', kind: 'pointer' }, -1],
    ['user_activation key', { t: 'user_activation', kind: 'key' }, -1],
    ['focus', { t: 'focus', editable: true }, 0],
    ['focus on a control', { t: 'focus', editable: false, control: true }, 0],
    ['key_forward', key, 5],
    ['key_forward at its caps', { ...key, key: 'k'.repeat(32), code: 'c'.repeat(32), keyCode: 65_535 }, 64],
    ['key_forward with an empty code and keyCode 0', { ...key, code: '', keyCode: 0 }, 1],
    ['escape', { t: 'escape' }, 0],
    ['open_url at 2,048', { t: 'open_url', url: url(2_048) }, 2_048],
    ['pagehide', { t: 'pagehide' }, 0],
    ['forbidden', { t: 'forbidden', name: 'link' }, 0],
    ['pong', { t: 'pong', n: 0 }, 0],
  ]
  for (const [name, message, size] of good) {
    it(`accepts ${name}`, () => {
      const checked = checkSurfaceMessage(structuredClone(message))
      expect(checked).toMatchObject({ ok: true, msg: message })
      // -1: a fixed word, which may or may not be counted.
      if (size >= 0) expect((checked as { size: number }).size).toBe(size)
    })
  }

  const bad: [string, unknown][] = [
    ['not an object', 'ready'],
    ['null', null],
    ['an array', [{ t: 'ready' }]],
    ['a buffer', new ArrayBuffer(4)],
    ['no type', {}],
    ['an unknown type', { t: 'eval' }],
    ['a prototype name as the type', { t: 'constructor' }],
    ["a realm's type", { t: 'bus', frame: '{}' }],
    ["a host's type", { t: 'surface_start' }],
    ['ready with a field', { t: 'ready', x: 1 }],
    ['escape with a field', { t: 'escape', x: 1 }],
    ['pagehide with a field', { t: 'pagehide', x: 1 }],
    ['forbidden with a name of its own', { t: 'forbidden', name: 'div' }],
    ['forbidden with no name', { t: 'forbidden' }],
    ['files with no paths', { t: 'files', id: 0, paths: [] }],
    ['files with 17 paths', { t: 'files', id: 0, paths: paths(17) }],
    ['files with a path of 1,025', { t: 'files', id: 0, paths: paths(1, 1_025) }],
    ['files with an empty path', { t: 'files', id: 0, paths: [''] }],
    ['files with a path that is no string', { t: 'files', id: 0, paths: [1] }],
    ['files with a negative id', { t: 'files', id: -1, paths: ['a'] }],
    ['start_failed over 2,000', { t: 'start_failed', message: 'm'.repeat(2_001) }],
    ['start_failed with no message', { t: 'start_failed' }],
    ['error with a message over 4,096', { t: 'error', message: 'm'.repeat(4_097) }],
    ['error with a stack over 16,384', { t: 'error', message: '', stack: 's'.repeat(16_385) }],
    ['error with an object for a message', { t: 'error', message: {} }],
    ['an activation of another kind', { t: 'user_activation', kind: 'wheel' }],
    ['an activation with no kind', { t: 'user_activation' }],
    ['focus with no boolean', { t: 'focus', editable: 1 }],
    ['focus with a control that is no boolean', { t: 'focus', editable: false, control: 1 }],
    ['key_forward with an empty key', { ...key, key: '' }],
    ['key_forward with a key of 33', { ...key, key: 'k'.repeat(33) }],
    ['key_forward with a code of 33', { ...key, code: 'c'.repeat(33) }],
    ['key_forward with keyCode 65,536', { ...key, keyCode: 65_536 }],
    ['key_forward with a negative keyCode', { ...key, keyCode: -1 }],
    ['key_forward with a fractional keyCode', { ...key, keyCode: 1.5 }],
    ...(['alt', 'ctrl', 'meta', 'shift', 'repeat', 'isComposing'] as const).flatMap((flag): [string, unknown][] => {
      const without: Record<string, unknown> = { ...key }
      delete without[flag]
      return [
        [`key_forward without ${flag}`, without],
        [`key_forward with ${flag} no boolean`, { ...key, [flag]: 'false' }],
      ]
    }),
    ['open_url with no url', { t: 'open_url', url: '' }],
    ['open_url over 2,048', { t: 'open_url', url: url(2_049) }],
    ['pong with a negative n', { t: 'pong', n: -1 }],
    ['pong with a fractional n', { t: 'pong', n: 0.5 }],
  ]
  for (const [name, message] of bad) {
    it(`refuses ${name}, without throwing`, () => {
      expect(checkSurfaceMessage(message)).toMatchObject({ ok: false, reason: expect.any(String) })
    })
  }

  it("C7: none of a surface's own messages is one a background may send", () => {
    for (const message of [{ t: 'user_activation', kind: 'pointer' }, key, { t: 'open_url', url: 'https://a/' }, { t: 'focus', editable: false }, { t: 'ready' }, { t: 'escape' }, { t: 'pagehide' }]) {
      expect(checkRealmMessage(message), message.t).toMatchObject({ ok: false })
    }
  })

  it('meters a surface at 200 messages and 1 MiB of text in a rolling second', () => {
    let now = 0
    const count = new RateMeter(() => now, 200, 1 << 20)
    for (let i = 0; i < 200; i++) expect(count.add(0)).toBeNull()
    expect(count.add(0)).not.toBeNull()
    now = 1_000
    const text = new RateMeter(() => now, 200, 1 << 20)
    expect(text.add(1 << 20)).toBeNull()
    expect(text.add(1)).not.toBeNull()
  })
})
