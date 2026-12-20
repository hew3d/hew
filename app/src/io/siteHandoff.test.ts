// @vitest-environment jsdom
/**
 * Contract of io/siteHandoff.ts (design skpwright-site-support D29 to D31) and
 * of the name rules D33 leans on (classifyDroppedFile).
 *
 * How the stubs work (an implementation must stay compatible with them):
 * - Module state (opener, accepted origin, timer, one-file flag) is reset per
 *   test with `vi.resetModules()` plus a fresh dynamic import.
 * - `SITE_HANDOFF_ORIGINS` ships holding only https://skpwright.com. Tests
 *   empty and refill the very array the module exports (`length = 0`, `push`),
 *   so the module MUST read that array at call time and must not copy it at
 *   load.
 * - `isTauri` is mocked through `./fileHost` with a getter on a hoisted flag,
 *   so the module MUST read `isTauri` from './fileHost' (a live binding).
 * - The test allowance is `import.meta.env.DEV || VITE_HEW_TEST === '1'`,
 *   read at call time. Vitest has DEV true, so the "allowance off" cases use
 *   `vi.stubEnv('DEV', false)` and `vi.stubEnv('VITE_HEW_TEST', '')`.
 * - The opener is a real jsdom window (an iframe's contentWindow) whose
 *   `postMessage` is spied, installed with Object.defineProperty on
 *   `window.opener`. Incoming messages are MessageEvents dispatched on window.
 */
import { setFlagsFromString } from 'node:v8'
import vm from 'node:vm'
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest'

setFlagsFromString('--expose-gc')
import { classifyDroppedFile } from './dropRouting'

const flags = vi.hoisted(() => ({ tauri: false }))
vi.mock('./fileHost', async (importOriginal) => {
  const real = await importOriginal<typeof import('./fileHost')>()
  return {
    ...real,
    get isTauri() {
      return flags.tauri
    },
  }
})

type Mod = typeof import('./siteHandoff')

const SITE = 'https://site.example:8443'
const OTHER = 'https://other.example'
const HEW_MSG = { hew: 'handoff', v: 1 }

let mod: Mod
let opener: Window
let strangerWindow: Window
let postSpy: ReturnType<typeof vi.fn>
const iframes: HTMLIFrameElement[] = []

function makeWindow(): Window {
  const f = document.createElement('iframe')
  document.body.appendChild(f)
  iframes.push(f)
  return f.contentWindow as Window
}

function setOpener(w: Window | null) {
  Object.defineProperty(window, 'opener', { configurable: true, writable: true, value: w })
}

function setUrl(url: string) {
  window.history.replaceState({}, '', url)
}

function bytes(n = 4): ArrayBuffer {
  return new Uint8Array(n).fill(7).buffer
}

function send(data: unknown, origin: string = SITE, source: Window | null = opener) {
  window.dispatchEvent(new MessageEvent('message', { data, origin, source }))
}

function fileMsg(over: Record<string, unknown> = {}) {
  return { ...HEW_MSG, type: 'file', name: 'house.skp', bytes: bytes(), ...over }
}

/** Messages the app posted to the opener, as [message, targetOrigin]. */
function posted(): Array<[Record<string, unknown>, string]> {
  return postSpy.mock.calls.map((c) => [c[0], c[1]] as [Record<string, unknown>, string])
}
function postedOfType(type: string) {
  return posted().filter(([m]) => m.type === type)
}

function allowanceOff() {
  vi.stubEnv('DEV', false)
  vi.stubEnv('VITE_HEW_TEST', '')
}

/**
 * Sends `bad`, proves nothing happened, then a valid file from `good` still
 * works. `good` defaults to SITE, the origin the list holds in this file.
 */
async function ignoredThenValid(bad: () => void, good: string = SITE) {
  const p = mod.receiveSiteHandoffFile()
  const before = postSpy.mock.calls.length
  let settled = false
  void p.then(() => (settled = true))
  bad()
  await Promise.resolve()
  await Promise.resolve()
  expect(settled).toBe(false)
  expect(postSpy.mock.calls.length).toBe(before) // no reply of any kind
  send(fileMsg(), good)
  expect(await p).not.toBeNull()
}

beforeEach(async () => {
  vi.resetModules()
  flags.tauri = false
  setUrl('/?handoff=1')
  opener = makeWindow()
  strangerWindow = makeWindow()
  postSpy = vi.fn()
  vi.spyOn(opener, 'postMessage').mockImplementation(postSpy as never)
  setOpener(opener)
  mod = await import('./siteHandoff')
  const list = mod.SITE_HANDOFF_ORIGINS as string[]
  list.length = 0
  list.push(SITE)
})

afterEach(() => {
  vi.useRealTimers()
  vi.unstubAllEnvs()
  vi.restoreAllMocks()
  for (const f of iframes.splice(0)) f.remove()
  setOpener(null)
  setUrl('/')
})

describe('SITE_HANDOFF_ORIGINS', () => {
  it('ships the Skpwright site origin only', async () => {
    vi.resetModules()
    const fresh = await import('./siteHandoff')
    expect(fresh.SITE_HANDOFF_ORIGINS).toEqual(['https://skpwright.com'])
  })
})

describe('siteHandoffRequested', () => {
  it('is true with the parameter, an opener and a listed origin', () => {
    allowanceOff()
    expect(mod.siteHandoffRequested()).toBe(true)
  })

  it('is false under Tauri', () => {
    flags.tauri = true
    expect(mod.siteHandoffRequested()).toBe(false)
  })

  it('is false without the handoff parameter', () => {
    setUrl('/?other=1')
    expect(mod.siteHandoffRequested()).toBe(false)
    setUrl('/')
    expect(mod.siteHandoffRequested()).toBe(false)
  })

  it('is false without an opener', () => {
    setOpener(null)
    expect(mod.siteHandoffRequested()).toBe(false)
  })

  it('is false in a shipped build with an empty origin list (the tab boots normally)', () => {
    allowanceOff()
    ;(mod.SITE_HANDOFF_ORIGINS as string[]).length = 0
    expect(mod.siteHandoffRequested()).toBe(false)
  })

  it('is true with an empty list when the test allowance is live (DEV)', () => {
    ;(mod.SITE_HANDOFF_ORIGINS as string[]).length = 0
    expect(mod.siteHandoffRequested()).toBe(true)
  })

  it('is true with an empty list when VITE_HEW_TEST is 1 and DEV is off', () => {
    vi.stubEnv('DEV', false)
    vi.stubEnv('VITE_HEW_TEST', '1')
    ;(mod.SITE_HANDOFF_ORIGINS as string[]).length = 0
    expect(mod.siteHandoffRequested()).toBe(true)
  })

  it('stays false with an empty list when VITE_HEW_TEST is anything but "1"', () => {
    vi.stubEnv('DEV', false)
    vi.stubEnv('VITE_HEW_TEST', 'true')
    ;(mod.SITE_HANDOFF_ORIGINS as string[]).length = 0
    expect(mod.siteHandoffRequested()).toBe(false)
  })
})

describe('stripSiteHandoffParam', () => {
  it('removes only handoff and keeps other parameters and the hash', () => {
    setUrl('/app/?a=1&handoff=1&b=two#frag')
    const replace = vi.spyOn(window.history, 'replaceState')
    mod.stripSiteHandoffParam()
    expect(replace).toHaveBeenCalledTimes(1)
    expect(window.location.pathname).toBe('/app/')
    expect(window.location.search).toBe('?a=1&b=two')
    expect(window.location.hash).toBe('#frag')
  })

  it('leaves a bare path when handoff was the only parameter', () => {
    setUrl('/?handoff=1')
    mod.stripSiteHandoffParam()
    expect(window.location.search).toBe('')
    expect(window.location.pathname).toBe('/')
  })

  it('removes a percent-encoded handoff name, keeping the others and the hash', () => {
    setUrl('/?%68andoff=1&x=2#h')
    expect(mod.siteHandoffRequested()).toBe(true)
    mod.stripSiteHandoffParam()
    expect(window.location.search).toBe('?x=2')
    expect(window.location.hash).toBe('#h')
  })

  it('keeps the hash when handoff was the only parameter', () => {
    setUrl('/?handoff=1#recv=abc')
    mod.stripSiteHandoffParam()
    expect(window.location.search).toBe('')
    expect(window.location.hash).toBe('#recv=abc')
  })
})

describe('receiveSiteHandoffFile: ready', () => {
  it('posts ready once per listed origin, each with that origin as targetOrigin', () => {
    allowanceOff()
    ;(mod.SITE_HANDOFF_ORIGINS as string[]).push(OTHER)
    void mod.receiveSiteHandoffFile()
    expect(posted()).toEqual([
      [{ ...HEW_MSG, type: 'ready' }, SITE],
      [{ ...HEW_MSG, type: 'ready' }, OTHER],
    ])
  })

  it('never reposts ready', () => {
    allowanceOff()
    vi.useFakeTimers()
    void mod.receiveSiteHandoffFile()
    const n = postSpy.mock.calls.length
    vi.advanceTimersByTime(60_000)
    expect(postSpy.mock.calls.length).toBe(n)
  })

  it('with the test allowance live, also posts ready with "*"', () => {
    void mod.receiveSiteHandoffFile()
    expect(postedOfType('ready').some(([, target]) => target === '*')).toBe(true)
  })

  it('with the allowance live and an empty list, posts ready with "*"', () => {
    ;(mod.SITE_HANDOFF_ORIGINS as string[]).length = 0
    void mod.receiveSiteHandoffFile()
    expect(postedOfType('ready').map(([, t]) => t)).toContain('*')
  })

  it('with the allowance live and a listed origin, posts ready to exactly that origin and "*"', () => {
    void mod.receiveSiteHandoffFile()
    expect(postedOfType('ready').map(([, t]) => t).sort()).toEqual([SITE, '*'].sort())
  })

  it('with the allowance live and an empty list, the only ready target is "*"', () => {
    ;(mod.SITE_HANDOFF_ORIGINS as string[]).length = 0
    void mod.receiveSiteHandoffFile()
    expect(postedOfType('ready').map(([, t]) => t)).toEqual(['*'])
  })

  it('never posts "*" when the allowance is off', () => {
    allowanceOff()
    void mod.receiveSiteHandoffFile()
    expect(posted().every(([, target]) => target !== '*')).toBe(true)
  })
})

describe('receiveSiteHandoffFile: accepting a file', () => {
  beforeEach(() => {
    allowanceOff()
  })

  it('accepts a valid file, replies received to event.origin, and resolves it', async () => {
    const p = mod.receiveSiteHandoffFile()
    const buf = bytes(5)
    send(fileMsg({ bytes: buf }))
    const file = await p
    expect(file).not.toBeNull()
    expect(file!.name).toBe('house.skp')
    expect(file!.host).toBe('site.example:8443')
    expect(file!.bytes).toBeInstanceOf(Uint8Array)
    expect(Array.from(file!.bytes)).toEqual([7, 7, 7, 7, 7])
    expect(postedOfType('received')).toEqual([[{ ...HEW_MSG, type: 'received' }, SITE]])
  })

  it('does not keep the received bytes reachable once the handoff finished', async () => {
    // The promise and file live only inside this helper, so the module's own
    // references are the only thing that can keep the bytes alive.
    const take = async (): Promise<WeakRef<Uint8Array>> => {
      const p = mod.receiveSiteHandoffFile()
      send(fileMsg({ bytes: bytes(64) }))
      return new WeakRef((await p)!.bytes)
    }
    const ref = await take()
    const gc = vm.runInNewContext('gc') as () => void
    for (let i = 0; i < 5 && ref.deref() !== undefined; i++) {
      await new Promise((resolve) => setTimeout(resolve, 0))
      gc()
    }
    expect(ref.deref()).toBeUndefined()
  })

  it('returns the base name after the last / or \\', async () => {
    for (const [given, base] of [
      ['/home/k/models/house.skp', 'house.skp'],
      ['C:\\Users\\k\\Plan.HEW', 'Plan.HEW'],
      ['mixed/dir\\thing.skp', 'thing.skp'],
    ]) {
      vi.resetModules()
      mod = await import('./siteHandoff')
      ;(mod.SITE_HANDOFF_ORIGINS as string[]).push(SITE)
      const p = mod.receiveSiteHandoffFile()
      send(fileMsg({ name: given }))
      expect((await p)!.name).toBe(base)
    }
  })

  it('accepts a name of exactly 255 characters', async () => {
    const name = 'a'.repeat(251) + '.skp'
    expect(name.length).toBe(255)
    const p = mod.receiveSiteHandoffFile()
    send(fileMsg({ name }))
    expect((await p)!.name).toBe(name)
  })

  it('accepts a name of 255 characters in total, counting the folders, with a short base name', async () => {
    const name = 'x'.repeat(245) + '/house.skp'
    expect(name.length).toBe(255)
    const p = mod.receiveSiteHandoffFile()
    send(fileMsg({ name }))
    expect((await p)!.name).toBe('house.skp')
  })

  it('takes the host from the sending origin', async () => {
    ;(mod.SITE_HANDOFF_ORIGINS as string[]).push(OTHER)
    const p = mod.receiveSiteHandoffFile()
    send(fileMsg(), OTHER)
    const file = await p
    expect(file!.host).toBe('other.example')
    expect(postedOfType('received')).toEqual([[{ ...HEW_MSG, type: 'received' }, OTHER]])
  })

  it('accepts a local origin only through the test allowance, replying to that origin', async () => {
    vi.unstubAllEnvs() // DEV is true again
    const p = mod.receiveSiteHandoffFile()
    send(fileMsg(), 'http://127.0.0.1:4173')
    const file = await p
    expect(file!.host).toBe('127.0.0.1:4173')
    expect(postedOfType('received')).toEqual([[{ ...HEW_MSG, type: 'received' }, 'http://127.0.0.1:4173']])
  })

  it('accepts http://localhost:<port> under VITE_HEW_TEST=1 with DEV off', async () => {
    vi.stubEnv('DEV', false)
    vi.stubEnv('VITE_HEW_TEST', '1')
    const p = mod.receiveSiteHandoffFile()
    send(fileMsg(), 'http://localhost:5173')
    expect((await p)!.host).toBe('localhost:5173')
  })
})

describe('receiveSiteHandoffFile: ignores everything else, silently', () => {
  beforeEach(() => {
    allowanceOff()
  })

  it('an origin off the list', async () => {
    await ignoredThenValid(() => send(fileMsg(), 'https://evil.example'))
  })

  it('a local origin when the allowance is off', async () => {
    await ignoredThenValid(() => send(fileMsg(), 'http://localhost:5173'))
  })

  it.each(['https://localhost:5173', 'http://localhost.evil.example:5173', 'http://127.0.0.1.evil.example:80'])(
    'a lookalike local origin %s even with the allowance live',
    async (origin) => {
      vi.unstubAllEnvs()
      await ignoredThenValid(() => send(fileMsg(), origin))
    },
  )

  it('a source that is not window.opener', async () => {
    await ignoredThenValid(() => send(fileMsg(), SITE, strangerWindow))
  })

  it('a null source', async () => {
    await ignoredThenValid(() => send(fileMsg(), SITE, null))
  })

  it('a wrong version', async () => {
    await ignoredThenValid(() => send(fileMsg({ v: 2 })))
  })

  it.each(['1', true])('a version given as %j, not the number 1', async (v) => {
    await ignoredThenValid(() => send(fileMsg({ v })))
  })

  it('a missing version', async () => {
    await ignoredThenValid(() => send({ hew: 'handoff', type: 'file', name: 'a.skp', bytes: bytes() }))
  })

  it('a wrong hew tag', async () => {
    await ignoredThenValid(() => send(fileMsg({ hew: 'other' })))
  })

  it('a wrong type', async () => {
    await ignoredThenValid(() => send(fileMsg({ type: 'ready' })))
  })

  it.each([null, undefined, 'text', 42, [], new ArrayBuffer(0)])('non-object data %j', async (data) => {
    await ignoredThenValid(() => send(data))
  })

  it('empty bytes', async () => {
    await ignoredThenValid(() => send(fileMsg({ bytes: new ArrayBuffer(0) })))
  })

  it('bytes that are a Uint8Array and not an ArrayBuffer', async () => {
    await ignoredThenValid(() => send(fileMsg({ bytes: new Uint8Array([1, 2, 3]) })))
  })

  it.each([undefined, null, 'abc', [1, 2], { byteLength: 3 }])('bytes of the wrong kind %j', async (b) => {
    await ignoredThenValid(() => send(fileMsg({ bytes: b })))
  })

  it.each([undefined, null, 5, {}, ['a.skp']])('a name that is not a string %j', async (name) => {
    await ignoredThenValid(() => send(fileMsg({ name })))
  })

  it('an empty name', async () => {
    await ignoredThenValid(() => send(fileMsg({ name: '' })))
  })

  it('a name of 256 characters', async () => {
    await ignoredThenValid(() => send(fileMsg({ name: 'a'.repeat(252) + '.skp' })))
  })

  it('a name of 256 characters in total, though its base name is short', async () => {
    // The limit counts the whole name, folders included: 246 + '/house.skp' is 256.
    const name = 'x'.repeat(246) + '/house.skp'
    expect(name.length).toBe(256)
    await ignoredThenValid(() => send(fileMsg({ name })))
  })

  it.each(['dir/', 'dir\\', 'a/b/', '/', '\\', 'C:\\dir\\', 'x\\y/'])('a name with an empty base name %j', async (name) => {
    await ignoredThenValid(() => send(fileMsg({ name })))
  })

  it('a message of the site\'s own `received` or `result` shape', async () => {
    await ignoredThenValid(() => send({ ...HEW_MSG, type: 'received' }))
  })
})

describe('receiveSiteHandoffFile: exact origin matching', () => {
  beforeEach(() => {
    allowanceOff()
    ;(mod.SITE_HANDOFF_ORIGINS as string[]).length = 0
  })

  it.each([
    'https://skpwright.example.evil.net',
    'https://evil.skpwright.example',
    'https://skpwright.example:8443',
    'http://skpwright.example',
    'null',
  ])('ignores %s when the list holds only https://skpwright.example', async (origin) => {
    ;(mod.SITE_HANDOFF_ORIGINS as string[]).push('https://skpwright.example')
    await ignoredThenValid(() => send(fileMsg(), origin), 'https://skpwright.example')
  })

  it('ignores https://skpwright.example when the list holds only https://skpwright.example:8443', async () => {
    ;(mod.SITE_HANDOFF_ORIGINS as string[]).push('https://skpwright.example:8443')
    await ignoredThenValid(() => send(fileMsg(), 'https://skpwright.example'), 'https://skpwright.example:8443')
  })
})

describe('receiveSiteHandoffFile: one file per page load', () => {
  beforeEach(() => {
    allowanceOff()
  })

  it('ignores a second valid file with no reply', async () => {
    const p = mod.receiveSiteHandoffFile()
    send(fileMsg())
    const file = await p
    const posts = postSpy.mock.calls.length
    send(fileMsg({ name: 'second.skp' }))
    await Promise.resolve()
    expect(postSpy.mock.calls.length).toBe(posts)
    expect(postedOfType('received')).toHaveLength(1)
    expect(file!.name).toBe('house.skp')
  })

  it('removes the listener once a file is accepted', async () => {
    const remove = vi.spyOn(window, 'removeEventListener')
    const p = mod.receiveSiteHandoffFile()
    send(fileMsg())
    await p
    expect(remove).toHaveBeenCalledWith('message', expect.any(Function), expect.anything())
  })

  it('an invalid file does not use up the one file', async () => {
    const p = mod.receiveSiteHandoffFile()
    send(fileMsg({ bytes: new ArrayBuffer(0) }))
    send(fileMsg())
    expect(await p).not.toBeNull()
  })

  it('a second call during the wait returns the same promise and posts nothing', async () => {
    const p1 = mod.receiveSiteHandoffFile()
    const posts = postSpy.mock.calls.length
    const p2 = mod.receiveSiteHandoffFile()
    expect(p2).toBe(p1)
    expect(postSpy.mock.calls.length).toBe(posts)
    send(fileMsg())
    expect(await p2).not.toBeNull()
  })

  it('a call after an accepted file resolves null, posts nothing, and takes no second file', async () => {
    const p = mod.receiveSiteHandoffFile()
    send(fileMsg())
    await p
    const posts = postSpy.mock.calls.length
    expect(await mod.receiveSiteHandoffFile()).toBeNull()
    expect(postSpy.mock.calls.length).toBe(posts)
    send(fileMsg({ name: 'second.skp' }))
    await Promise.resolve()
    expect(postedOfType('ready')).toHaveLength(1)
    expect(postedOfType('received')).toHaveLength(1)
  })
})

describe('receiveSiteHandoffFile: the 120 s wait', () => {
  beforeEach(() => {
    allowanceOff()
    vi.useFakeTimers()
  })

  it('resolves null after 120 s and removes the listener', async () => {
    const remove = vi.spyOn(window, 'removeEventListener')
    const p = mod.receiveSiteHandoffFile()
    let result: unknown = 'pending'
    void p.then((v) => (result = v))
    await vi.advanceTimersByTimeAsync(119_999)
    expect(result).toBe('pending')
    await vi.advanceTimersByTimeAsync(1)
    expect(result).toBeNull()
    expect(remove.mock.calls.some(([type]) => type === 'message')).toBe(true)
  })

  it('ignores a valid file that arrives after the timeout, with no reply', async () => {
    const p = mod.receiveSiteHandoffFile()
    await vi.advanceTimersByTimeAsync(120_000)
    expect(await p).toBeNull()
    const posts = postSpy.mock.calls.length
    send(fileMsg())
    await vi.advanceTimersByTimeAsync(0)
    expect(postSpy.mock.calls.length).toBe(posts)
    expect(postedOfType('received')).toHaveLength(0)
  })

  it('junk from an off-list origin does not extend the wait: still null at 120 s', async () => {
    const p = mod.receiveSiteHandoffFile()
    let result: unknown = 'pending'
    void p.then((v) => (result = v))
    await vi.advanceTimersByTimeAsync(100_000)
    send(fileMsg(), 'https://evil.example')
    send({ hew: 'handoff', v: 1, type: 'nonsense' }, 'https://evil.example')
    await vi.advanceTimersByTimeAsync(19_000) // 119 s
    send(fileMsg({ v: 2 }), SITE)
    send('junk', 'https://evil.example')
    await vi.advanceTimersByTimeAsync(999) // 119.999 s
    expect(result).toBe('pending')
    await vi.advanceTimersByTimeAsync(1) // 120 s
    expect(result).toBeNull()
  })

  it('a call after the timeout resolves null, posts no ready, and takes no file', async () => {
    const p = mod.receiveSiteHandoffFile()
    await vi.advanceTimersByTimeAsync(120_000)
    expect(await p).toBeNull()
    const posts = postSpy.mock.calls.length
    expect(await mod.receiveSiteHandoffFile()).toBeNull()
    expect(postSpy.mock.calls.length).toBe(posts)
    send(fileMsg())
    await vi.advanceTimersByTimeAsync(0)
    expect(postedOfType('ready')).toHaveLength(1)
    expect(postedOfType('received')).toHaveLength(0)
  })

  it('a file inside the window cancels the timer: the promise stays the file', async () => {
    const p = mod.receiveSiteHandoffFile()
    await vi.advanceTimersByTimeAsync(60_000)
    send(fileMsg())
    const file = await p
    await vi.advanceTimersByTimeAsync(200_000)
    expect(file).not.toBeNull()
    expect(vi.getTimerCount()).toBe(0)
  })

  it('the result waits on a person: reply works long after 120 s', async () => {
    const p = mod.receiveSiteHandoffFile()
    send(fileMsg())
    const file = await p
    await vi.advanceTimersByTimeAsync(10 * 60_000)
    file!.reply('opened')
    expect(postedOfType('result')).toEqual([[{ ...HEW_MSG, type: 'result', status: 'opened' }, SITE]])
  })
})

describe('SiteHandoffFile.reply', () => {
  beforeEach(() => {
    allowanceOff()
  })

  async function accepted() {
    const p = mod.receiveSiteHandoffFile()
    send(fileMsg())
    return (await p)!
  }

  it.each(['opened', 'declined', 'failed', 'unsupported'] as const)(
    'sends result %s to the sending origin',
    async (status) => {
      const file = await accepted()
      file.reply(status)
      expect(postedOfType('result')).toEqual([[{ ...HEW_MSG, type: 'result', status }, SITE]])
    },
  )

  it('sends result once; later calls do nothing', async () => {
    const file = await accepted()
    file.reply('declined')
    file.reply('opened')
    file.reply('declined')
    expect(postedOfType('result')).toHaveLength(1)
    expect(postedOfType('result')[0][0].status).toBe('declined')
  })

  it('does not send a result before it is called', async () => {
    await accepted()
    expect(postedOfType('result')).toHaveLength(0)
  })

  it('replies to the origin that sent the file when two are listed', async () => {
    ;(mod.SITE_HANDOFF_ORIGINS as string[]).push(OTHER)
    const p = mod.receiveSiteHandoffFile()
    send(fileMsg(), OTHER)
    const file = await p
    file!.reply('failed')
    expect(postedOfType('result')).toEqual([[{ ...HEW_MSG, type: 'result', status: 'failed' }, OTHER]])
  })
})

// D33: the kind a handoff opens is decided by name through classifyDroppedFile.
// dropRouting.test.ts already pins the full table; these are the handoff cases.
describe('D33 name rules at classifyDroppedFile', () => {
  it.each([
    ['house.skp', 'import-skp'],
    ['HOUSE.SKP', 'import-skp'],
    ['/dl/House.Skp', 'import-skp'],
    ['C:\\dl\\house.skp', 'import-skp'],
    ['plan.hew', 'open'],
    ['PLAN.HEW', 'open'],
    ['cube.stl', 'import-model'],
    ['box.dae', 'import-model'],
    ['thing.glb', 'import-model'],
    ['scene.gltf', 'import-model'],
    ['photo.png', 'image'],
    ['house.skp.txt', 'unsupported'],
    ['house.skb', 'unsupported'],
    ['.skp', 'unsupported'],
    ['skp', 'unsupported'],
  ] as const)('%s -> %s', (name, kind) => {
    expect(classifyDroppedFile(name)).toBe(kind)
  })
})
