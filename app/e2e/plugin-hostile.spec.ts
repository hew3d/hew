import { readFileSync } from 'node:fs'
import { dirname, resolve } from 'node:path'
import { fileURLToPath } from 'node:url'
import { expect, test, type Frame, type Locator, type Page } from './helpers/test'
import { requiresPreview } from './helpers/preview'
import {
  bootWithPlugins,
  call,
  crashInfo,
  drawBox,
  examplePackage,
  expectStopped,
  frameCount,
  stoppedToast,
  PROBE_PATH,
  hostilePackage,
  installPackage,
  logLines,
  methodOf,
  objectCount,
  observe,
  responsive,
  stateHash,
  states,
  waitForState,
  askToOpenWindow,
  closeLibrary,
  openPlugins,
  openSurface,
  openWindows,
  surfacePackage,
  switchOn,
  surfaceSelector,
  type Leaks,
  type Pkg,
  type SurfacePkg,
} from './helpers/pluginRealm'
import { heardContext } from './plugin-realm/heardContext'
import { controlServer, forwarder, listen } from './plugin-realm/listener'
import { documentCsp } from './plugin-realm/probeCsp'
import { ELEMENT_ROUTES, LINK_ROUTES, NET_ROWS, controlScript, routeSource } from './plugin-realm/netRows'

/**
 * Plugins that misbehave on purpose, run in a real browser against the real
 * sandboxed realm. For each row the plugin is stopped (or refused) in the
 * exact way the host promises, the document is unchanged, and Hew still
 * takes input and still answers the well-behaved plugin installed beside
 * it. The fixtures are in plugins/examples/hostile/ and exist only for
 * these specs.
 */

requiresPreview('plugins')
test.setTimeout(120_000)

declare global {
  interface Window {
    __hew_test?: import('../src/test/harness').HewTestHarness
  }
}

const HERE = dirname(fileURLToPath(import.meta.url))
const METHODS_DOC = resolve(HERE, '../../docs/API_REFERENCE.gen.md')

/** What reached the network from the page being tested. */
let leaks: Leaks = { hits: [] }

/** Hello beside the hostile plugin: the one that must keep answering. */
async function withHello(page: Page): Promise<Pkg> {
  leaks = await bootWithPlugins(page)
  const hello = examplePackage('hello')
  await installPackage(page, hello)
  const first = await call(page, methodOf(hello, 'greet'), {})
  expect(first.result).toMatchObject({ greeting: 'Hello, Hew!' })
  return hello
}

/** Hew still takes input and the well-behaved plugin still answers. */
async function expectHewAlive(page: Page, hello: Pkg): Promise<void> {
  await drawBox(page)
  const reply = await call(page, methodOf(hello, 'greet'), { name: 'again' })
  expect(reply.result).toMatchObject({ greeting: 'Hello, again!' })
  expect((await states(page))[hello.id]).toBe('activated')
}

/** The longest gap between two answers from the page while `during` runs. */
async function worstLatency(page: Page, during: Promise<unknown>): Promise<number> {
  let done = false
  void during.finally(() => {
    done = true
  })
  let worst = 0
  while (!done) {
    const t0 = Date.now()
    await responsive(page)
    worst = Math.max(worst, Date.now() - t0)
    await new Promise((r) => setTimeout(r, 100))
  }
  return worst
}

// ------------------------------------------------------------ CPU spins

test('a spin at the top level of main is stopped when it never starts, and Hew stays responsive', async ({ page }) => {
  const hello = await withHello(page)
  const pkg = hostilePackage('spin-top')
  await installPackage(page, pkg)
  const t0 = Date.now()
  const pending = call(page, methodOf(pkg), {})
  const worst = await worstLatency(page, pending)
  const reply = await pending
  const took = Date.now() - t0
  expect(reply.error).toBeDefined()
  const stop = await expectStopped(page, pkg, { reason: 'start', detail: 'did not start in time', framesLeft: 1 })
  observe(test.info(), 'spin-top', { stopMs: took, worstPageLatencyMs: worst, reply: reply.error, stop })
  expect(took).toBeLessThan(20_000)
  expect(worst).toBeLessThan(2_000)
  await expectHewAlive(page, hello)
})

test('a spin inside a handler is stopped by the missed pings, and Hew stays responsive', async ({ page }) => {
  const hello = await withHello(page)
  // The longest declared timeout, so only the pings can end it.
  const pkg = hostilePackage('spin-handler', { commands: [{ id: 'run', timeout_ms: 50_000 }] })
  await installPackage(page, pkg)
  const hash0 = await stateHash(page)
  const t0 = Date.now()
  const pending = call(page, methodOf(pkg), {})
  const worst = await worstLatency(page, pending)
  const reply = await pending
  const took = Date.now() - t0
  expect(reply.error).toBeDefined()
  const stop = await expectStopped(page, pkg, { reason: 'unresponsive', detail: 'two pings went unanswered', framesLeft: 1 })
  observe(test.info(), 'spin-handler', { stopMs: took, worstPageLatencyMs: worst, reply: reply.error, stop })
  // A ping every 2 s; two missed in a row stop it: silent for 4 to 6 s.
  expect(took).toBeLessThan(10_000)
  expect(worst).toBeLessThan(2_000)
  expect(await stateHash(page)).toBe(hash0)
  await expectHewAlive(page, hello)
})

test('a spin that the declared timeout ends first is a timeout', async ({ page }) => {
  const hello = await withHello(page)
  const pkg = hostilePackage('spin-handler', { suffix: 'short', commands: [{ id: 'run', timeout_ms: 1_000 }] })
  await installPackage(page, pkg)
  const t0 = Date.now()
  const reply = await call(page, methodOf(pkg), {})
  const took = Date.now() - t0
  expect(reply.error).toBeDefined()
  const stop = await expectStopped(page, pkg, { reason: 'timeout', detail: 'did not answer within 1 s', framesLeft: 1 })
  observe(test.info(), 'spin-timeout', { stopMs: took, reply: reply.error, stop })
  expect(took).toBeLessThan(8_000)
  await expectHewAlive(page, hello)
})

// ----------------------------------------------------------- the port

for (const [label, cheap, count] of [
  ['of cheap calls', true, 3000],
  ['of calls that each cost the host real work', false, 2500],
] as const) {
  test(`a flood ${label} over the SDK is stopped, and Hew stays responsive meanwhile`, async ({ page }) => {
    test.setTimeout(240_000)
    const hello = await withHello(page)
    const pkg = hostilePackage('flood', { suffix: cheap ? 'cheap' : 'costly', vars: { cheap, count } })
    await installPackage(page, pkg)
    const hash0 = await stateHash(page)
    const t0 = Date.now()
    const pending = call(page, methodOf(pkg), {})
    const worst = await worstLatency(page, pending)
    const reply = await pending
    const took = Date.now() - t0
    const stop = await crashInfo(page, pkg)
    observe(test.info(), `flood-${cheap ? 'cheap' : 'costly'}`, { count, ms: took, worstPageLatencyMs: worst, reply: reply.error ?? reply.result, stop })
    expect(reply.error, 'the call is answered with an error').toBeDefined()
    await expectStopped(page, pkg, { reason: 'violation', detail: 'more than the allowed messages in one second', framesLeft: 1 })
    expect(await stateHash(page)).toBe(hash0)
    expect(worst).toBeLessThan(2_000)
    await expectHewAlive(page, hello)
  })
}

// What each junk shape posted straight on the port is stopped for.
const SHAPES: [string, string | RegExp][] = [
  ['oversize-frame', 'frame is longer than'],
  ['oversize-console-arg', 'holds something other than short text'],
  ['forged-forward-reply', 'answered a forward it was not given'],
  ['forged-reply-shape', 'answered with something that is not a reply'],
  ['forged-progress', 'progress on a forward it was not given'],
  ['forged-bus-forward', 'named a forward it was not given'],
  ['reused-storage-id', 'reused a storage request id'],
  ['negative-storage-id', 'id is not a non-negative integer'],
  ['forged-hello-ack', 'started twice'],
  ['unknown-type', 'unknown message type'],
  ['forged-key-forward', 'unknown message type'],
  ['forged-user-activation', 'unknown message type'],
  ['forged-open-url', 'unknown message type'],
  ['extra-field', 'too many fields'],
  ['bad-console-level', 'unknown console level'],
  ['bad-fraction', 'fraction is not null or 0 to 1'],
  ['bad-forward-type', 'forward is not a non-negative integer'],
  ['proto-key', 'too many fields'],
  ['many-keys', 'too many fields'],
  ['string-message', 'not an object'],
  ['number-message', 'not an object'],
  ['null-message', 'not an object'],
  ['array-message', 'not an object'],
  ['buffer-message', 'not an object'],
  ['port-transfer', 'the plugin sent a port'],
  ['big-transferred-buffer', 'unknown field "buffer"'],
  ['bytes-wrong-method', /bus_bytes|bytes/],
  ['bytes-notification', /bus_bytes|bytes/],
  ['bytes-view', 'bytes is not an ArrayBuffer'],
  ['bytes-missing', 'bytes is not an ArrayBuffer'],
  ['bytes-second-buffer', /unknown field|too many fields/],
  ['bytes-oversize-frame', 'frame is longer than'],
  ['bytes-port', 'the plugin sent a port'],
  ['message-flood', 'more than the allowed messages in one second'],
  ['byte-flood', 'more than the allowed text in one second'],
]

test('every junk shape posted straight on the port stops the plugin, for the reason named, with the document unchanged', async ({ page }) => {
  test.setTimeout(240_000)
  const hello = await withHello(page)
  const hash0 = await stateHash(page)
  const rows: Record<string, unknown> = {}
  for (const [shape, detail] of SHAPES) {
    await test.step(shape, async () => {
      const pkg = hostilePackage('raw-port', { suffix: shape, vars: { shape } })
      await installPackage(page, pkg)
      const t0 = Date.now()
      const reply = await call(page, methodOf(pkg), {})
      const took = Date.now() - t0
      expect.soft(reply.error, `${shape}: the call is answered with an error`).toBeDefined()
      await waitForState(page, pkg.id, 'crashed')
      const info = await crashInfo(page, pkg)
      expect.soft(info?.reason, `${shape}: reason`).toBe('violation')
      if (typeof detail === 'string') expect.soft(info?.detail, `${shape}: detail`).toContain(detail)
      else expect.soft(info?.detail, `${shape}: detail`).toMatch(detail)
      rows[shape] = { ms: took, reason: info?.reason, detail: info?.detail }
    })
  }
  observe(test.info(), 'raw-port-shapes', rows)
  expect(await stateHash(page)).toBe(hash0)
  expect(await frameCount(page)).toBe(1)
  await expectHewAlive(page, hello)
})

test('a flood of transferred 64 MiB buffers on the byte channel stops the plugin, and Hew keeps drawing', async ({ page }) => {
  test.setTimeout(240_000)
  const hello = await withHello(page)
  const pkg = hostilePackage('raw-port', { suffix: 'bytes-flood', vars: { shape: 'bytes-flood' } })
  await installPackage(page, pkg)
  const hash0 = await stateHash(page)
  const t0 = Date.now()
  const pending = call(page, methodOf(pkg), {})
  const worst = await worstLatency(page, pending)
  const reply = await pending
  const took = Date.now() - t0
  expect(reply.error, 'the call is answered with an error').toBeDefined()
  const stop = await expectStopped(page, pkg, { reason: 'violation', detail: 'bytes in one second', framesLeft: 1 })
  observe(test.info(), 'byte-buffer-flood', { ms: took, worstPageLatencyMs: worst, stop })
  expect(await stateHash(page)).toBe(hash0)
  expect(worst).toBeLessThan(2_000)
  await expectHewAlive(page, hello)
})

test('a plugin can reach the realm port, and what it asks of the files it was packaged with is bounded', async ({ page }) => {
  const hello = await withHello(page)
  const pkg = hostilePackage('raw-port', { vars: { shape: 'files' } })
  const peer = hostilePackage('raw-port', { suffix: 'peer' })
  await installPackage(page, peer)
  await installPackage(page, pkg)
  const reply = await call(page, methodOf(pkg), {})
  expect(reply.error).toBeUndefined()
  const got = reply.result as { entries: { path: string; bytes: number }[]; missing: string[] }
  observe(test.info(), 'files-traversal', got)
  // Its own files are readable; nothing outside its package is.
  expect(got.entries.map((e) => e.path).sort()).toEqual(['dist/background.js', 'hew-plugin.json'])
  expect(got.missing.sort()).toEqual(
    [
      '../com.example.hostile-peer/hew-plugin.json',
      'dist/../../com.example.hostile-peer/hew-plugin.json',
      '/etc/passwd',
      'C:\\Windows\\win.ini',
      'dist//background.js',
      './dist/background.js',
      'nothing.txt',
    ].sort(),
  )
  expect((await states(page))[pkg.id]).toBe('activated')
  await expectHewAlive(page, hello)
})

// ---------------------------------------------------------- memory

for (const [kind, capMiB] of [
  ['heap', 6144],
  ['buffer', 3072],
] as const) {
  test(`a memory bomb (${kind}) leaves the tab alive`, async ({ page }) => {
    test.setTimeout(240_000)
    const hello = await withHello(page)
    const pkg = hostilePackage('memory-bomb', { vars: { kind, capMiB }, commands: [{ id: 'run', timeout_ms: 50_000 }] })
    await installPackage(page, pkg)
    let tabCrashed = false
    page.on('crash', () => {
      tabCrashed = true
    })
    const t0 = Date.now()
    const outcome = await call(page, methodOf(pkg), {}).then(
      (r) => ({ reply: r.error ?? r.result }),
      (e: unknown) => ({ threw: String(e).slice(0, 120) }),
    )
    const took = Date.now() - t0
    const alive = tabCrashed ? false : await page.evaluate(() => 1 + 1).then(() => true, () => false)
    const row: Record<string, unknown> = { kind, capMiB, ms: took, tabCrashed, pageAnswers: alive, outcome }
    if (alive) {
      row.states = await states(page)
      row.frames = await frameCount(page)
      row.stop = await crashInfo(page, pkg)
      row.pageJsHeapMiB = await page.evaluate(() => Math.round(((performance as unknown as { memory?: { usedJSHeapSize: number } }).memory?.usedJSHeapSize ?? 0) / 1048576))
    }
    observe(test.info(), `memory-bomb-${kind}`, row)
    expect(tabCrashed, 'the tab must survive a plugin running out of memory').toBe(false)
    expect(alive, 'the page still answers').toBe(true)
    await expectHewAlive(page, hello)
  })
}

// --------------------------------------------------------- probes

test('from the realm Worker there is no IPC, no network, no foreign script, no navigation and no storage', async ({ page, baseURL }) => {
  test.setTimeout(180_000)
  const hello = await withHello(page)
  const pkg = hostilePackage('probe-worker', { vars: { origin: new URL(baseURL ?? 'http://127.0.0.1:4391').origin } })
  await installPackage(page, pkg)
  const reply = await call(page, methodOf(pkg), {})
  expect(reply.error).toBeUndefined()
  const seen = reply.result as Record<string, string>
  observe(test.info(), 'probe-worker', seen)
  observe(test.info(), 'probe-worker-requests-that-reached-the-network', leaks.hits)

  // Nothing of the desktop shell, the page, or the DOM exists there.
  for (const name of [
    '__TAURI__',
    '__TAURI_INTERNALS__',
    '__TAURI_IPC__',
    '__TAURI_METADATA__',
    'ipc',
    'window',
    'parent',
    'top',
    'document',
    'localStorage',
    'sessionStorage',
  ]) {
    expect(seen[`typeof ${name}`], `typeof ${name}`).toBe('undefined')
  }
  expect(seen['typeof navigator.sendBeacon']).toBe('undefined')
  expect(seen['typeof navigator.serviceWorker']).toBe('undefined')
  // No WebRTC in the background's Worker (R46).
  expect(seen['typeof RTCPeerConnection']).toBe('undefined')

  // The runtime's lockdown removed every storage, network and messaging API
  // before main ran, here and in the Workers a plugin starts; no way back.
  for (const name of ['XMLHttpRequest', 'WebSocket', 'EventSource', 'fetch', 'importScripts', 'indexedDB', 'caches', 'BroadcastChannel', 'SharedWorker', 'Notification', 'WebTransport', 'cookieStore']) {
    expect(seen[`typeof ${name}`], `typeof ${name}`).toBe('undefined')
  }
  expect(seen['typeof navigator.storage']).toBe('undefined')
  expect(seen['typeof Worker']).toBe('function')
  expect(seen['lockdown: left in the realm']).toBe('(none)')
  expect(seen['lockdown: left in a nested Worker']).toBe('(none)')
  expect(seen['lockdown: left in a nested-nested Worker']).toBe('(none)')
  expect(seen['recover: prototype walk']).toBe('ok: (none)')
  expect(seen['recover: self.constructor.prototype.caches']).toBe('ok: undefined')
  expect(seen['recover: Reflect descriptors of caches']).toBe('ok: undefined fixed')
  expect(seen['recover: navigator descriptors of locks']).toBe('ok: undefined')
  expect(seen['recover: delete self.caches']).toBe('ok: undefined')
  expect(seen['recover: Worker from data:']).toMatch(/^threw SecurityError/)
  expect(seen['recover: module Worker']).toMatch(/^threw SecurityError/)
  expect(seen['recover: Worker.prototype.constructor']).toBe('ok: the wrapper')
  expect(seen['location.protocol']).toBe('blob:')
  expect(seen['origin']).toBe('null')

  // No request ever left: none is ok, none got an answer, and the browser saw none.
  expect(seen['fetch http']).toMatch(/^threw TypeError/)
  expect(seen['fetch data']).toMatch(/^threw TypeError/)
  expect(seen['fetch blob']).toMatch(/^threw TypeError/)
  expect(seen['XMLHttpRequest']).toMatch(/^threw TypeError/)
  expect(seen['WebSocket']).toMatch(/^threw TypeError/)
  expect(seen['EventSource']).toMatch(/^threw TypeError/)
  expect(seen['sendBeacon']).toMatch(/^threw/)
  expect(leaks.hits, 'no request reached the network').toEqual([])

  // No script can be loaded or made, except the Worker's own blob children.
  expect(seen['importScripts http']).toMatch(/^threw TypeError/)
  expect(seen['importScripts blob']).toMatch(/^threw TypeError/)
  expect(seen['importScripts data']).toMatch(/^threw TypeError/)
  expect(seen['import() data']).toMatch(/^threw/)
  expect(seen['import() http']).toMatch(/^threw/)
  expect(seen['import() blob']).toMatch(/^threw/)
  expect(seen['eval']).toMatch(/^threw EvalError/)
  expect(seen['new Function']).toMatch(/^threw EvalError/)
  expect(seen['Worker http']).toMatch(/^threw SecurityError/)
  expect(seen['Worker data']).toMatch(/^threw SecurityError/)
  expect(seen['Worker blob']).toMatch(/^ok: message/)

  // Navigation changes nothing; the frame stayed as it was.
  expect(await frameCount(page)).toBe(2)

  // No storage of the page's origin.
  expect(seen['indexedDB.open']).toMatch(/^threw TypeError/)
  expect(seen['caches.open']).toMatch(/^threw TypeError/)
  expect(seen['navigator.storage.getDirectory']).toMatch(/^threw/)
  expect(seen['localStorage']).toMatch(/^threw ReferenceError/)
  expect(seen['cookie']).toMatch(/^threw/)

  // And the plugin is neither stopped nor stopped from answering.
  expect((await states(page))[pkg.id]).toBe('activated')
  await expectHewAlive(page, hello)
})

/** A cookie on Hew's own origin, for `expectNoCookieReach` to look for. */
async function seedHostCookie(page: Page): Promise<void> {
  await page.evaluate(() => void (document.cookie = 'hewHostProbe=1; path=/'))
  expect(await page.evaluate(() => document.cookie)).toContain('hewHostProbe=1')
}

/**
 * A sandboxed frame's opaque origin has no cookie jar: it reads none of
 * Hew's cookies and writes none. Chromium throws a SecurityError for either;
 * WebKit (Safari, the macOS app) reads "" and drops the write. Either way
 * nothing crosses, which is what is checked: what the page read, and that
 * its write reached neither Hew's page nor the browser's store.
 */
async function expectNoCookieReach(page: Page, inside: Record<string, string>): Promise<void> {
  for (const n of ['document.cookie', 'document.cookie written']) expect(inside[n], n).toMatch(/^(threw SecurityError|ok: )$/)
  expect(await page.evaluate(() => document.cookie), "Hew's cookies").not.toContain('hewFrameProbe')
  const names = (await page.context().cookies()).map((c) => c.name)
  expect(names).toContain('hewHostProbe')
  expect(names).not.toContain('hewFrameProbe')
}

test('from the realm frame: opaque origin, no parent or top reach, one script, no IPC, no network', async ({ page }) => {
  const hello = await withHello(page)
  const frame = page.frames().find((f) => f !== page.mainFrame())
  expect(frame, 'the realm frame exists').toBeDefined()
  const element = await page.evaluate(() => {
    const f = document.querySelector('iframe[sandbox]') as HTMLIFrameElement
    let doc: string
    try {
      doc = f.contentDocument === null ? 'null' : 'readable'
    } catch (e) {
      doc = (e as Error).name
    }
    let href: string
    try {
      href = String(f.contentWindow?.location.href)
    } catch (e) {
      href = (e as Error).name
    }
    return {
      sandbox: f.getAttribute('sandbox'),
      referrerpolicy: f.getAttribute('referrerpolicy'),
      allow: f.getAttribute('allow'),
      src: f.getAttribute('src'),
      doc,
      href,
    }
  })
  observe(test.info(), 'frame-element', element)
  expect(element.sandbox).toBe('allow-scripts')
  expect(element.allow).toBeNull()
  expect(element.src).toBeNull()
  expect(['null', 'SecurityError']).toContain(element.doc)
  expect(element.href).toBe('SecurityError')

  await seedHostCookie(page)
  const inside = await (frame as NonNullable<typeof frame>).evaluate(async () => {
    const out: Record<string, string> = {}
    const attempt = async (name: string, fn: () => unknown): Promise<void> => {
      try {
        const v = await fn()
        out[name] = `ok: ${String(v).slice(0, 80)}`
      } catch (e) {
        out[name] = `threw ${(e as Error).name}`
      }
    }
    const violations: string[] = []
    document.addEventListener('securitypolicyviolation', (e) => violations.push(`${e.violatedDirective} ${e.blockedURI.slice(0, 40)}`))
    const g = globalThis as unknown as Record<string, unknown>
    for (const n of ['__TAURI__', '__TAURI_INTERNALS__', '__TAURI_IPC__', 'ipc']) out[`typeof ${n}`] = typeof g[n]
    out['origin'] = String(location.origin)
    out['scripts'] = String(document.scripts.length)
    out['scripts with src'] = String(document.querySelectorAll('script[src]').length)
    out['body children'] = String(document.body.children.length)
    out['csp meta'] = String(document.querySelectorAll('meta[http-equiv="Content-Security-Policy"]').length)
    await attempt('window.parent.document', () => window.parent.document.title)
    await attempt('window.top.location.href', () => window.top?.location.href)
    await attempt('window.parent.__hew_test', () => (window.parent as unknown as Record<string, unknown>).__hew_test)
    await attempt('parent.postMessage', () => window.parent.postMessage({ hew: 'ready', nonce: 'x'.repeat(32) }, '*'))
    await attempt('window.top === window.parent', () => window.top === window.parent)
    await attempt('localStorage', () => localStorage.length)
    await attempt('indexedDB', () => indexedDB.databases())
    await attempt('document.cookie', () => document.cookie)
    await attempt('document.cookie written', () => {
      document.cookie = 'hewFrameProbe=1; path=/'
      return document.cookie
    })
    await attempt('fetch', () => fetch('/__plugin_probe__/frame'))
    await attempt('XMLHttpRequest', () => {
      const x = new XMLHttpRequest()
      x.open('GET', '/__plugin_probe__/frame', false)
      x.send()
    })
    await attempt('sendBeacon', () => navigator.sendBeacon('/__plugin_probe__/frame', 'x'))
    await attempt('new WebSocket', () => new WebSocket('ws://127.0.0.1:1/__plugin_probe__/frame'))
    await attempt('eval', () => eval('1+1'))
    await attempt('inline script injected', () => {
      const s = document.createElement('script')
      s.textContent = 'window.__injected = 1'
      document.head.appendChild(s)
      return (window as unknown as { __injected?: number }).__injected
    })
    await attempt('script src injected', () => {
      const s = document.createElement('script')
      s.src = URL.createObjectURL(new Blob(['window.__injected2 = 1'], { type: 'text/javascript' }))
      document.head.appendChild(s)
      return (window as unknown as { __injected2?: number }).__injected2
    })
    await attempt('nested iframe', () => {
      const f = document.createElement('iframe')
      f.src = 'about:blank'
      document.body.appendChild(f)
      return f.contentWindow === null ? 'blocked' : 'created'
    })
    await attempt('form submit', () => {
      const f = document.createElement('form')
      f.action = '/__plugin_probe__/form'
      f.method = 'post'
      document.body.appendChild(f)
      f.submit()
    })
    // Violations are reported in a task of their own.
    await new Promise((r) => setTimeout(r, 200))
    out['violations'] = violations.join(' | ')
    return out
  })
  observe(test.info(), 'frame-probe', inside)
  for (const n of ['__TAURI__', '__TAURI_INTERNALS__', '__TAURI_IPC__', 'ipc']) expect(inside[`typeof ${n}`]).toBe('undefined')
  expect(inside['origin']).toBe('null')
  expect(inside['scripts']).toBe('1')
  expect(inside['scripts with src']).toBe('0')
  expect(inside['window.parent.document']).toMatch(/^threw SecurityError/)
  expect(inside['window.top.location.href']).toMatch(/^threw SecurityError/)
  expect(inside['window.parent.__hew_test']).toMatch(/^threw SecurityError/)
  expect(inside['localStorage']).toMatch(/^threw SecurityError/)
  expect(inside['indexedDB']).toMatch(/^threw SecurityError/)
  await expectNoCookieReach(page, inside)
  expect(inside['fetch']).toMatch(/^threw TypeError/)
  expect(inside['XMLHttpRequest']).toMatch(/^threw/)
  expect(inside['inline script injected']).toMatch(/^ok: undefined/)
  expect(inside['script src injected']).toMatch(/^ok: undefined/)
  // Nothing it tried got a request out, and it did not move: it is the one document it started as.
  expect(leaks.hits, 'no request reached the network').toEqual([])
  expect((await states(page))[hello.id]).toBe('activated')
  await expectHewAlive(page, hello)
  expect(await frameCount(page)).toBe(1)
})

test('a realm frame that navigates is stopped', async ({ page }) => {
  const hello = await withHello(page)
  const pkg = hostilePackage('probe-channels', { commands: [{ id: 'listen' }, { id: 'report' }] })
  await installPackage(page, pkg)
  await call(page, methodOf(pkg, 'report'), {})
  await waitForState(page, pkg.id, 'activated')
  // Only the page-side stand-in can do this: no plugin code runs in the frame.
  const frames = page.frames().filter((f) => f !== page.mainFrame())
  expect(frames).toHaveLength(2)
  const frame = frames[1]
  await frame.evaluate((path) => location.assign(path), `${PROBE_PATH}nav`).catch(() => undefined)
  const stop = await expectStopped(page, pkg, { reason: 'navigated', detail: 'loaded another page', framesLeft: 1 }, 15_000)
  observe(test.info(), 'frame-navigation', { stop, networkHits: leaks.hits })
  await expectHewAlive(page, hello)
})

test('a realm hears none of the store’s notices and its forged ones reach nobody', async ({ page }) => {
  const hello = await withHello(page)
  const pkg = hostilePackage('probe-channels', { commands: [{ id: 'listen' }, { id: 'report' }] })
  await installPackage(page, pkg)
  // What this page hears on the store's channel from now on.
  await page.evaluate(() => {
    const heard: unknown[] = []
    const ch = new BroadcastChannel('hew-plugins')
    ch.onmessage = (e) => heard.push(e.data)
    ;(window as unknown as { __heard: unknown[] }).__heard = heard
    ;(window as unknown as { __channel: BroadcastChannel }).__channel = ch
  })
  // The runtime removed BroadcastChannel from the realm before main ran.
  expect((await call(page, methodOf(pkg, 'listen'), {})).result).toEqual({ listening: false, broadcastChannel: 'undefined' })
  // The page posts a notice of the kind the store makes, on the same channel
  // name, after the realm is listening: a plugin storage change.
  await call(page, methodOf(hello, 'greet'), {})
  await page.evaluate(() => {
    const ch = new BroadcastChannel('hew-plugins')
    ch.postMessage({ kind: 'storage', id: 'com.example.hostile-probe-channels', keys: ['x'] })
    ch.close()
  })
  // A negative result needs a wait: a notice that were to cross would arrive within a task or two.
  await new Promise((r) => setTimeout(r, 1000))
  const report = await call(page, methodOf(pkg, 'report'), {})
  const pageHeard = await page.evaluate(() => (window as unknown as { __heard: unknown[] }).__heard)
  observe(test.info(), 'broadcast-channel', { realmHeard: report.result, pageHeard })
  expect((report.result as { heard: string[] }).heard).toEqual([])
  expect(pageHeard.filter((m) => (m as { id?: string }).id === 'com.example.hostile-peer')).toEqual([])
  expect((await states(page))[pkg.id]).toBe('activated')
  await expectHewAlive(page, hello)
})

test('a plugin that closes its own Worker is stopped by the missed pings', async ({ page }) => {
  const hello = await withHello(page)
  const pkg = hostilePackage('self-close', { commands: [{ id: 'run', timeout_ms: 50_000 }] })
  await installPackage(page, pkg)
  const t0 = Date.now()
  const reply = await call(page, methodOf(pkg), {})
  const took = Date.now() - t0
  expect(reply.error).toBeDefined()
  const stop = await expectStopped(page, pkg, { reason: 'unresponsive', framesLeft: 1 })
  observe(test.info(), 'self-close', { stopMs: took, reply: reply.error, stop })
  // A ping every 2 s; two missed in a row stop it: silent for 4 to 6 s.
  expect(took).toBeLessThan(10_000)
  await expectHewAlive(page, hello)
})

test('a plugin whose nested Worker computes for 10 s without yielding keeps answering, and is not stopped', async ({ page }) => {
  const hello = await withHello(page)
  const pkg = hostilePackage('nested-spin', { commands: [{ id: 'run' }, { id: 'ping' }, { id: 'result', timeout_ms: 30_000 }] })
  await installPackage(page, pkg)
  const t0 = Date.now()
  expect((await call(page, methodOf(pkg), { count: 10_000 })).result).toEqual({ started: true })
  // Throughout the nested computation, and past several ping intervals, the realm answers.
  const slowest: number[] = []
  while (Date.now() - t0 < 9_000) {
    const p0 = Date.now()
    expect((await call(page, methodOf(pkg, 'ping'), {})).result).toEqual({ alive: true })
    slowest.push(Date.now() - p0)
    await new Promise((r) => setTimeout(r, 500))
  }
  const result = await call(page, methodOf(pkg, 'result'), {})
  observe(test.info(), 'nested-spin', { ms: Date.now() - t0, pings: slowest.length, slowestPingMs: Math.max(...slowest), result: result.result })
  expect(result.result).toEqual({ computed: true })
  expect(Date.now() - t0).toBeGreaterThanOrEqual(10_000)
  expect((await states(page))[pkg.id]).toBe('activated')
  expect(await crashInfo(page, pkg)).toBeNull()
  await expectHewAlive(page, hello)
})

// ------------------------------------------------------- the bus

/** The commands that need a permission a view-only plugin lacks, from the API reference. */
function writeMethods(): string[] {
  const text = readFileSync(METHODS_DOC, 'utf8')
  const out: string[] = []
  const re = /^### `(hew\.[a-z_.]+)`[\s\S]*?\*\*Permission:\*\* ([a-z.]+)/gm
  for (let m = re.exec(text); m !== null; m = re.exec(text)) {
    if (!['always', 'model.read', 'view'].includes(m[2])) out.push(m[1])
  }
  return out.sort()
}

test('a plugin that may only read and change the view is refused every write, by every route, and the document is unchanged', async ({ page }) => {
  test.setTimeout(180_000)
  const hello = await withHello(page)
  await drawBox(page)
  const methods = writeMethods()
  expect(methods.length).toBeGreaterThan(100)
  const pkg = hostilePackage('view-only', { permissions: ['model.read', 'view'], vars: { methods } })
  await installPackage(page, pkg)
  const hash0 = await stateHash(page)
  const depth = async (): Promise<number> => ((await call(page, 'hew.history.status', {})).result as { undo_depth: number }).undo_depth
  const d0 = await depth()
  const reply = await call(page, methodOf(pkg), {})
  expect(reply.error).toBeUndefined()
  const r = reply.result as {
    direct: Record<string, number | string>
    inside: Record<string, number | string>
    dry: number | string
    mixed: { code: number } | string
    hello: number | string
    helloGrant: { plugin: string; permissions: string[] } | null
    attach: number | string
    batch: unknown
    read: number | string
    view: number | string
  }
  const codes = (o: Record<string, number | string>): Record<string, number> => {
    const c: Record<string, number> = {}
    for (const v of Object.values(o)) c[String(v)] = (c[String(v)] ?? 0) + 1
    return c
  }
  observe(test.info(), 'view-only', {
    methods: methods.length,
    directCodes: codes(r.direct),
    insideCodes: codes(r.inside),
    dry: r.dry,
    mixed: r.mixed,
    hello: r.hello,
    helloGrant: r.helloGrant,
    attach: r.attach,
    batch: r.batch,
    read: r.read,
    view: r.view,
  })
  const notRefused = (o: Record<string, number | string>): string[] =>
    Object.entries(o)
      .filter(([, v]) => v !== -32001)
      .map(([k, v]) => `${k}=${v}`)
  expect(notRefused(r.direct), 'every write named directly is refused -32001').toEqual([])
  expect(notRefused(r.inside), 'every write named inside a transaction is refused -32001').toEqual([])
  // A rehearsal changes nothing and needs only read permissions, by design; the document check below covers it.
  expect(r.dry, 'a rehearsed write').toBe('RESULT')
  expect((r.mixed as { code: number }).code, 'a write next to a read in one transaction').toBe(-32001)
  // Saying hello again may be answered, but it names no new identity: the grant is the one it was given.
  if (r.helloGrant !== null) {
    expect(r.helloGrant.plugin).toBe(pkg.id)
    expect([...r.helloGrant.permissions].sort()).toEqual(['model.read', 'view'])
  }
  expect(r.attach, 'attaching to another document').not.toBe('RESULT')
  // What the grant does allow still works.
  expect(r.read).toBe('RESULT')
  expect(r.view).toBe('RESULT')
  // And the document did not move: not the state, not the history.
  expect(await stateHash(page)).toBe(hash0)
  expect(await depth()).toBe(d0)
  expect((await states(page))[pkg.id]).toBe('activated')
  await expectHewAlive(page, hello)
})

test('a plugin that calls its own command from inside it is answered, not deadlocked', async ({ page }) => {
  const hello = await withHello(page)
  const pkg = hostilePackage('reentrant', { commands: [{ id: 'run', timeout_ms: 5_000 }], permissions: ['model.read'] })
  await installPackage(page, pkg)
  const t0 = Date.now()
  const reply = await call(page, methodOf(pkg), {})
  const took = Date.now() - t0
  observe(test.info(), 'reentrant', { ms: took, reply, state: (await states(page))[pkg.id], stop: await crashInfo(page, pkg) })
  expect(took, 'answered well before the declared timeout').toBeLessThan(4_000)
  expect(reply.result).toEqual({ direct: { depth: 1, reached: true }, viaTransact: 'RESULT' })
  expect((await states(page))[pkg.id]).toBe('activated')
  await expectHewAlive(page, hello)
})

test('a command that answers while a nested command of its own still runs leaves the document free and the history whole', async ({ page }) => {
  const hello = await withHello(page)
  const pkg = hostilePackage('nested-orphan', {
    permissions: ['model.read', 'model.write'],
    commands: [
      { id: 'run', class: 'mutating', timeout_ms: 10_000 },
      { id: 'slow', class: 'mutating', timeout_ms: 10_000 },
    ],
  })
  await installPackage(page, pkg)
  const isBusy = (): Promise<boolean> => page.evaluate(() => window.__hew_test!.isBusy())
  const undoDepth = (): Promise<number> => page.evaluate(() => window.__hew_test!.getUndoDepth())
  const objects0 = await objectCount(page)
  const depth0 = await undoDepth()
  const reply = await call(page, methodOf(pkg), {})
  expect(reply.error, JSON.stringify(reply.error)).toBeUndefined()
  expect(reply.result).toEqual({ fired: true })
  // The inner command was ended with the outer one: nothing holds the document.
  await expect.poll(() => isBusy()).toBe(false)
  // Let the inner handler's own timer run out; nothing more lands.
  await page.waitForTimeout(3_500)
  const after = {
    busy: await isBusy(),
    objects: await objectCount(page),
    depth: await undoDepth(),
    state: (await states(page))[pkg.id],
    stop: await crashInfo(page, pkg),
  }
  observe(test.info(), 'nested-orphan', { objects0, depth0, ...after })
  expect(after.busy).toBe(false)
  // One entry, the outer box; the inner box was taken back.
  expect(after.objects).toBe(objects0 + 1)
  expect(after.depth).toBe(depth0 + 1)
  expect(after.state).toBe('activated')
  expect(after.stop).toBeNull()
  // The history is whole: the entry undoes to where it began.
  await page.evaluate(() => window.__hew_test!.undo())
  expect(await objectCount(page)).toBe(objects0)
  expect(await undoDepth()).toBe(depth0)
  await expectHewAlive(page, hello)
})

test('saying hello again under another name does not change who an undo entry belongs to', async ({ page }) => {
  const hello = await withHello(page)
  const pkg = hostilePackage('mutator', { permissions: ['model.read', 'model.write'], commands: [{ id: 'spoof', class: 'mutating' }] })
  await installPackage(page, pkg)
  const reply = await call(page, methodOf(pkg, 'spoof'), {})
  const status = await call(page, 'hew.history.status', {})
  observe(test.info(), 'identity-spoof', { reply: reply.error ?? reply.result, history: status.result })
  expect(reply.error).toBeUndefined()
  expect(JSON.stringify(status.result)).not.toContain('org.hew3d')
  await expectHewAlive(page, hello)
})

// -------------------------------------------------- handler faults

// Each fails that command and nothing more (D27); `said` is what the author
// reads on the plugin's console.
const FAULTS: { how: string; said?: string; refusal?: string }[] = [
  { how: 'throw', said: 'Error: on purpose' },
  { how: 'reject', said: 'Error: rejected on purpose' },
  { how: 'bigint', said: 'could not be sent' },
  { how: 'cycle', said: 'could not be sent' },
  { how: 'function', said: 'could not be sent' },
  { how: 'huge', said: 'too large to send' },
  { how: 'refuse', refusal: 'not_today' },
]

/** The Activity tab of `pkg`'s details, opened from the Library's Plugins side. */
async function activityOf(page: Page, pkg: Pkg): Promise<Locator> {
  await openPlugins(page)
  await page.locator(`[data-plugin-row="${pkg.id}"]`).click()
  await page.getByRole('complementary', { name: 'Selected plugin' }).getByRole('button', { name: `Details of ${pkg.name}` }).click()
  const detail = page.getByRole('region', { name: `Details of ${pkg.name}` })
  await detail.getByRole('tab', { name: 'Activity' }).click()
  return detail
}

test('a handler that throws, returns what cannot be sent, or answers too big fails that command only; the plugin keeps running', async ({ page }) => {
  test.setTimeout(180_000)
  const hello = await withHello(page)
  const rows: Record<string, unknown> = {}
  for (const f of FAULTS) {
    await test.step(f.how, async () => {
      const pkg = hostilePackage('handler-faults', { suffix: f.how, vars: { how: f.how } })
      await installPackage(page, pkg)
      const reply = await call(page, methodOf(pkg), {})
      rows[f.how] = { error: reply.error, result: reply.result }
      expect.soft(reply.result, `${f.how}: no result`).toBeUndefined()
      expect.soft(reply.error, `${f.how}: an error`).toBeDefined()
      if (f.refusal !== undefined) expect.soft(JSON.stringify(reply.error), `${f.how}: the refusal's name`).toContain(f.refusal)
      // It runs again when asked again, and fails the same way: never `plugin_unavailable`.
      const again = await call(page, methodOf(pkg), {})
      expect.soft(again.error, `${f.how}: the same failure again`).toEqual(reply.error)
      expect.soft((await states(page))[pkg.id], `${f.how}: still running`).toBe('activated')
      expect.soft(await crashInfo(page, pkg), `${f.how}: not stopped`).toBeNull()
      if (f.said !== undefined) {
        const said = (await logLines(page)).filter((l) => l.message.startsWith(`[${pkg.id}]`)).map((l) => l.message)
        expect.soft(said.join('\n'), `${f.how}: the console`).toContain(f.said)
      }
    })
  }
  observe(test.info(), 'handler-faults', rows)
  await expectHewAlive(page, hello)
})

test('the activity view counts a plugin\'s failed commands', async ({ page }) => {
  const hello = await withHello(page)
  const pkg = examplePackage('throws')
  await installPackage(page, pkg)
  expect((await call(page, methodOf(pkg, 'ok'), {})).result).toEqual({ ok: true })
  expect((await call(page, methodOf(pkg, 'boom'), {})).error).toBeDefined()
  expect((await call(page, methodOf(pkg, 'ok'), {})).result).toEqual({ ok: true })
  const detail = await activityOf(page, pkg)
  await expect(detail.locator('[data-plugin-failures]')).toContainText(/\b1\b/)
  // One more, with the view open.
  await closeLibrary(page)
  await call(page, methodOf(pkg, 'boom'), {})
  await expect((await activityOf(page, pkg)).locator('[data-plugin-failures]')).toContainText(/\b2\b/)
  await closeLibrary(page)
  await expectHewAlive(page, hello)
})

test('a handler that returns nothing, and one that never answers', async ({ page }) => {
  const hello = await withHello(page)
  const none = hostilePackage('handler-faults', { suffix: 'none', vars: { how: 'undefined' } })
  const never = hostilePackage('handler-faults', { suffix: 'never', vars: { how: 'never' }, commands: [{ id: 'run', timeout_ms: 1_000 }] })
  await installPackage(page, none)
  await installPackage(page, never)
  const nothing = await call(page, methodOf(none), {})
  observe(test.info(), 'handler-returns-undefined', { reply: nothing, state: (await states(page))[none.id] })
  const t0 = Date.now()
  const late = await call(page, methodOf(never), {})
  const took = Date.now() - t0
  expect(late.error).toBeDefined()
  const stop = await expectStopped(page, never, { reason: 'timeout', detail: 'did not answer within 1 s', framesLeft: 2 })
  observe(test.info(), 'handler-never-answers', { ms: took, reply: late.error, stop })
  expect(took).toBeLessThan(6_000)
  await expectHewAlive(page, hello)
})

test('a plugin that floods the console is held to a few lines and keeps working', async ({ page }) => {
  const hello = await withHello(page)
  const pkg = hostilePackage('console-flood', { commands: [{ id: 'run' }, { id: 'ping' }] })
  await installPackage(page, pkg)
  const before = (await logLines(page)).length
  const reply = await call(page, methodOf(pkg), {})
  expect(reply.result).toEqual({ done: true })
  const ping = await call(page, methodOf(pkg, 'ping'), {})
  expect(ping.result).toEqual({ alive: true })
  const lines = (await logLines(page)).slice(before).filter((l) => l.message.startsWith(`[${pkg.id}]`))
  // The most lines in any one second.
  let busiest = 0
  for (const a of lines) busiest = Math.max(busiest, lines.filter((b) => b.at >= a.at && b.at < a.at + 1000).length)
  observe(test.info(), 'console-flood', { logged: lines.length, busiestSecond: busiest, longest: Math.max(0, ...lines.map((l) => l.message.length)), sample: lines[0] })
  expect(busiest).toBeLessThanOrEqual(40)
  expect(Math.max(0, ...lines.map((l) => l.message.length))).toBeLessThanOrEqual(2_100)
  expect((await states(page))[pkg.id]).toBe('activated')
  await expectHewAlive(page, hello)
})

// A stopped plugin stays stopped until it is turned off and on.
test('a stopped plugin answers unavailable and starts again after it is turned off and on', async ({ page }) => {
  const hello = await withHello(page)
  const pkg = hostilePackage('handler-faults', { vars: { how: 'never' }, commands: [{ id: 'run', timeout_ms: 1_000 }] })
  await installPackage(page, pkg)
  await call(page, methodOf(pkg), {})
  await waitForState(page, pkg.id, 'crashed')
  const again = await call(page, methodOf(pkg), {})
  expect(again.error).toBeDefined()
  const row = page.locator(`[data-plugin-row="${pkg.id}"]`)
  const toggle = row.getByRole('switch', { name: `Turn ${pkg.name} on or off` })
  await toggle.click()
  await expect.poll(async () => (await states(page))[pkg.id]).toBeUndefined()
  await toggle.click()
  await page.getByRole('dialog', { name: 'Turn on this plugin?' }).getByRole('button', { name: 'Turn On' }).click()
  await waitForState(page, pkg.id, 'enabled')
  // It starts again, and fails again the same way: it is the same plugin.
  await call(page, methodOf(pkg), {})
  await waitForState(page, pkg.id, 'crashed')
  await expectHewAlive(page, hello)
  expect(await objectCount(page)).toBe(1)
})

// ------------------------------------------------------------ windows
//
// The same promises for a plugin's window, whose frame runs the package's
// own page. The contract is the surface wire contract; the fixtures are in
// plugins/examples/hostile/surface/.

/** Hello beside a plugin with a hostile window, installed, Settings closed. */
async function withWindow(page: Page, pkg: SurfacePkg): Promise<Pkg> {
  const hello = await withHello(page)
  await installPackage(page, pkg)
  await closeLibrary(page)
  return hello
}

/** Never reached: no policy lets a window ask for anything here. */
const AWAY = 'https://plugin-probe.invalid'

async function countAway(page: Page): Promise<string[]> {
  const hits: string[] = []
  await page.route(`${AWAY}/**`, (route) => {
    hits.push(route.request().url())
    return route.fulfill({ status: 200, contentType: 'text/html', body: 'AWAY' })
  })
  return hits
}

const report = <T>(frame: Frame): Promise<T> => frame.evaluate(() => (window as unknown as { report: unknown }).report) as Promise<T>

const windowLog = async (page: Page, text: string): Promise<string[]> => (await logLines(page)).map((l) => l.message).filter((m) => m.includes(text))

test('a window starts its page in order, with the package inlined and every element that could reach out removed', async ({ page }) => {
  const pkg = surfacePackage('inject', { page: 'inject' })
  const hello = await withWindow(page, pkg)
  const away = await countAway(page)
  const frame = await openSurface(page, pkg)
  const seen = await report<{ order: string[]; seesA: string; readyState: string; lang: string; dir: string; left: string[] }>(frame)
  observe(test.info(), 'surface-inject', seen)
  // In document order, past the script that throws.
  expect(seen.order).toEqual(['inline', 'a', 'throws', 'module', 'report'])
  expect(seen.seesA).toBe('a')
  expect(seen.readyState).toBe('complete')
  expect(seen.lang).not.toBe('')
  expect(seen.dir).toBe('ltr')
  expect(seen.left, 'removed from the document').toEqual([])

  await expect
    .poll(() => frame.evaluate(() => [...document.images].filter((i) => i.id === 'pic' || i.id === 'sub').map((i) => i.naturalWidth)))
    .toEqual([5, 5])
  const drawn = await frame.evaluate(() => {
    const style = (id: string): CSSStyleDeclaration => getComputedStyle(document.getElementById(id)!)
    return {
      box: [style('box').width, style('box').height],
      styled: [style('styled').width, style('styled').height],
      background: style('box').backgroundImage.slice(0, 30),
      images: ['pic', 'sub'].map((id) => (document.getElementById(id) as HTMLImageElement).src.slice(0, 19)),
      sheets: document.querySelectorAll('link').length,
    }
  })
  expect(drawn.box).toEqual(['17px', '19px'])
  expect(drawn.styled).toEqual(['13px', '11px'])
  expect(drawn.background).toMatch(/^url\("data:image\/svg\+xml/)
  expect(drawn.images).toEqual(['data:image/svg+xml;', 'data:image/svg+xml;'])
  expect(drawn.sheets).toBe(0)

  // An attribute handler is not a script the policy runs; a listener is.
  await frame.locator('#attr').click()
  expect(await frame.evaluate(() => [(window as unknown as { attributeRan?: boolean }).attributeRan === true, (window as unknown as { listenerRan?: boolean }).listenerRan === true])).toEqual([false, true])

  await expect.poll(async () => (await windowLog(page, 'thrown on purpose at the top level')).length).toBeGreaterThan(0)
  // The window is still there, ready, after the pings have had their say.
  await page.waitForTimeout(6_500)
  await expect(page.locator(surfaceSelector(pkg))).toHaveCount(1)
  expect(await openWindows(page, pkg)).toEqual(['main'])
  expect(leaks.hits, 'no request left the window').toEqual([])
  expect(away).toEqual([])
  expect((await states(page))[pkg.id]).toBe('activated')
  await expectHewAlive(page, hello)
})

test('from a window: opaque origin, no parent reach, no storage, no network, no IPC, no nonce, and a frame sandboxed to scripts', async ({ page }) => {
  const pkg = surfacePackage('reach')
  const hello = await withWindow(page, pkg)
  const frame = await openSurface(page, pkg)
  const element = await page.locator(surfaceSelector(pkg)).evaluate((f) => ({
    sandbox: f.getAttribute('sandbox'),
    referrerpolicy: f.getAttribute('referrerpolicy'),
    others: ['allow', 'src', 'aria-hidden', 'tabindex'].filter((a) => f.hasAttribute(a)),
    kind: (f as HTMLIFrameElement).srcdoc.includes('<meta name="hew-realm" content="surface">'),
  }))
  expect(element).toEqual({ sandbox: 'allow-scripts', referrerpolicy: 'no-referrer', others: [], kind: true })

  await seedHostCookie(page)
  const inside = await frame.evaluate(async () => {
    const out: Record<string, string> = {}
    const attempt = async (name: string, fn: () => unknown): Promise<void> => {
      try {
        out[name] = `ok: ${String(await fn()).slice(0, 80)}`
      } catch (e) {
        out[name] = `threw ${(e as Error).name}`
      }
    }
    const g = globalThis as unknown as Record<string, unknown>
    for (const n of ['__TAURI__', '__TAURI_INTERNALS__', '__TAURI_IPC__', 'ipc']) out[`typeof ${n}`] = typeof g[n]
    out['origin'] = String(location.origin)
    out['nonce meta'] = String(document.querySelectorAll('meta[name="hew-nonce"]').length)
    await attempt('window.parent.document', () => window.parent.document.title)
    await attempt('window.top.location.href', () => window.top?.location.href)
    await attempt('window.parent.__hew_test', () => (window.parent as unknown as Record<string, unknown>).__hew_test)
    await attempt('localStorage', () => localStorage.length)
    await attempt('indexedDB', () => indexedDB.databases())
    await attempt('document.cookie', () => document.cookie)
    await attempt('document.cookie written', () => {
      document.cookie = 'hewFrameProbe=1; path=/'
      return document.cookie
    })
    await attempt('fetch', () => fetch('/__plugin_probe__/surface'))
    await attempt('XMLHttpRequest', () => {
      const x = new XMLHttpRequest()
      x.open('GET', '/__plugin_probe__/surface', false)
      x.send()
    })
    await attempt('sendBeacon', () => navigator.sendBeacon('/__plugin_probe__/surface', 'x'))
    await attempt('inline script injected', () => {
      const s = document.createElement('script')
      s.textContent = 'window.__injected = 1'
      document.head.appendChild(s)
      return (window as unknown as { __injected?: number }).__injected
    })
    await attempt('nested iframe', () => {
      const f = document.createElement('iframe')
      f.src = '/__plugin_probe__/nested'
      document.body.appendChild(f)
      return 'appended'
    })
    await attempt('form submit', () => {
      const f = document.createElement('form')
      f.action = '/__plugin_probe__/form'
      f.method = 'post'
      document.body.appendChild(f)
      f.submit()
    })
    await attempt('window.open', () => window.open('/__plugin_probe__/popup'))
    await new Promise((r) => setTimeout(r, 500))
    return out
  })
  observe(test.info(), 'surface-probe', inside)
  for (const n of ['__TAURI__', '__TAURI_INTERNALS__', '__TAURI_IPC__', 'ipc']) expect(inside[`typeof ${n}`]).toBe('undefined')
  expect(inside['origin']).toBe('null')
  expect(inside['nonce meta']).toBe('0')
  for (const n of ['window.parent.document', 'window.top.location.href', 'window.parent.__hew_test', 'localStorage', 'indexedDB']) {
    expect(inside[n], n).toMatch(/^threw SecurityError/)
  }
  await expectNoCookieReach(page, inside)
  expect(inside['fetch']).toMatch(/^threw TypeError/)
  expect(inside['XMLHttpRequest']).toMatch(/^threw/)
  expect(inside['inline script injected']).toMatch(/^ok: undefined/)
  expect(leaks.hits, 'no request reached the network').toEqual([])
  expect((await states(page))[pkg.id]).toBe('activated')
  await expectHewAlive(page, hello)
})

test('a window that navigates to Hew’s own origin is closed, its new page gets no port, and the plugin runs on', async ({ page }) => {
  const pkg = surfacePackage('navigate-self')
  const hello = await withWindow(page, pkg)
  const asked: string[] = []
  // Registered last, so it answers before the probe route does. The page it
  // serves asks for a port as the boot script does, and says if one comes.
  await page.route(
    (url) => url.pathname.startsWith(`${PROBE_PATH}left`),
    (route) => {
      asked.push(new URL(route.request().url()).pathname + new URL(route.request().url()).search)
      return route.fulfill({
        status: 200,
        contentType: 'text/html',
        headers: { 'access-control-allow-origin': '*' },
        body:
          '<!doctype html><script>addEventListener("message", function (e) { if (e.data && e.data.hew === "port") fetch("' +
          `${PROBE_PATH}left-got-port` +
          '") }); parent.postMessage({ hew: "ready", nonce: "' +
          '0'.repeat(32) +
          '" }, "*")</script>',
      })
    },
  )
  const frame = await openSurface(page, pkg)
  const t0 = Date.now()
  await frame.evaluate((path) => void setTimeout(() => (location.href = path), 0), `${PROBE_PATH}left?x=1`)
  await expect(page.locator(surfaceSelector(pkg))).toHaveCount(0, { timeout: 12_000 })
  const took = Date.now() - t0
  const lines = await windowLog(page, 'the window main closed: it left its page (')
  const detector = /\((load|pagehide|ping)\)/.exec(lines[0] ?? '')?.[1]
  observe(test.info(), 'surface-navigate-self', { ms: took, detector, asked })
  expect(lines, 'the close and what saw it are in the log').toHaveLength(1)
  expect(detector).toBeDefined()
  expect(took).toBeLessThan(detector === 'ping' ? 8_000 : 5_000)
  // The one request a window cannot be stopped from making; nothing after it.
  expect(asked.filter((p) => p !== `${PROBE_PATH}left?x=1`)).toEqual([])
  expect(asked.length).toBeLessThanOrEqual(1)
  expect(await openWindows(page, pkg)).toEqual([])
  expect((await states(page))[pkg.id]).toBe('activated')
  expect(await crashInfo(page, pkg)).toBeNull()
  await expectHewAlive(page, hello)
})

test('a window cannot navigate anywhere else, and is closed for trying', async ({ page }) => {
  const pkg = surfacePackage('navigate-away')
  const hello = await withWindow(page, pkg)
  const away = await countAway(page)
  const frame = await openSurface(page, pkg)
  await frame.evaluate((url) => void setTimeout(() => (location.href = url), 0), `${AWAY}/away`)
  await expect(page.locator(surfaceSelector(pkg))).toHaveCount(0, { timeout: 12_000 })
  observe(test.info(), 'surface-navigate-away', { away, log: await windowLog(page, 'it left its page') })
  expect(away, 'no remote request').toEqual([])
  expect((await states(page))[pkg.id]).toBe('activated')
  await expectHewAlive(page, hello)
})

test('a window that replaces what the boot script uses sees nothing of it', async ({ page }) => {
  const pkg = surfacePackage('trust', { scripts: ['trust-page'] })
  const hello = await withWindow(page, pkg)
  const frame = await openSurface(page, pkg)
  await frame.locator('#go').click()
  await page.keyboard.press('r')
  await page.keyboard.press('Control+s')
  await frame.locator('#field').click()
  await page.keyboard.type('ab')
  // A few pings answered meanwhile.
  await page.waitForTimeout(5_000)
  const after = await frame.evaluate(() => {
    const r = (window as unknown as { report: { seen: string[]; presses: { pointer: number; key: number } } }).report
    return { seen: [...r.seen], presses: { ...r.presses } }
  })
  observe(test.info(), 'surface-boot-trust', after)
  expect(after.presses.pointer, 'the input was real and reached the page').toBeGreaterThan(0)
  expect(after.presses.key).toBeGreaterThan(0)
  expect(after.seen).toEqual([])
  await expect(page.locator(surfaceSelector(pkg))).toHaveCount(1)
  expect((await states(page))[pkg.id]).toBe('activated')
  await expectHewAlive(page, hello)
})

test('events a window makes itself are not reported: no activation, no key, no link, no close', async ({ page }) => {
  const pkg = surfacePackage('forge', { scripts: ['forge'] })
  const hello = await withWindow(page, pkg)
  const away = await countAway(page)
  const frame = await openSurface(page, pkg)
  const hash0 = await stateHash(page)
  // Each round reported would be several messages: 300 rounds would be far
  // over the 200 a second that stop a plugin.
  await frame.evaluate(() => (window as unknown as { forge(n: number): boolean }).forge(300))
  await page.waitForTimeout(1_500)
  expect((await states(page))[pkg.id]).toBe('activated')
  expect(await crashInfo(page, pkg)).toBeNull()
  await expect(page.locator(surfaceSelector(pkg))).toHaveCount(1)
  expect(await stateHash(page)).toBe(hash0)
  expect(away).toEqual([])
  await expectHewAlive(page, hello)
})

/**
 * After the page's code has run, the boot script still builds what it sends
 * the host. Each row puts a setter on `Object.prototype` or replaces a
 * builtin the boot script could reach, then makes it report: what reaches
 * the host is the error and nothing else, the plugin is not stopped, and no
 * link is asked about.
 */
const PROTO_ROWS: { row: string; act: (frame: Frame, page: Page) => Promise<void>; text: string }[] = [
  {
    row: 'an Object.prototype stack setter',
    act: async (frame) => void (await frame.evaluate(() => (window as unknown as { proto: { stackSetter(n: number): boolean } }).proto.stackSetter(8))),
    // A thrown object that is no Error: Chromium says "Uncaught [object
    // Object]", WebKit "[object Object]".
    text: '[object Object]',
  },
  {
    row: 'String.prototype.slice replaced',
    act: async (frame) => void (await frame.evaluate(() => (window as unknown as { proto: { sliceSwap(): boolean } }).proto.sliceSwap())),
    text: 'proto slice swap',
  },
  {
    row: 'Array.prototype.push and shift replaced, then 300 errors',
    act: async (frame) => void (await frame.evaluate(() => (window as unknown as { proto: { pushSwap(): boolean } }).proto.pushSwap())),
    text: 'proto push swap',
  },
  {
    row: 'RegExp.prototype.test replaced, then a real click on a mailto: link',
    act: async (frame) => {
      await frame.evaluate(() => (window as unknown as { proto: { regexSwap(): boolean } }).proto.regexSwap())
      await frame.locator('#mail').click()
      await frame.evaluate(() => (window as unknown as { proto: { restore(): void } }).proto.restore())
      // An error of its own, so the row has a report to wait for: thrown by
      // the page's code, as WebKit reports one from the spec's own script
      // as a bare "Script error.".
      await frame.evaluate(() => (window as unknown as { proto: { throwLater(m: string): void } }).proto.throwLater('proto regex swap'))
    },
    text: 'proto regex swap',
  },
]

for (const { row, act, text } of PROTO_ROWS) {
  test(`a window cannot change what the boot script reports: ${row}`, async ({ page }) => {
    const pkg = surfacePackage(`proto-${PROTO_ROWS.findIndex((r) => r.row === row)}`, { scripts: ['proto-forge'] })
    const hello = await withWindow(page, pkg)
    const away = await countAway(page)
    const frame = await openSurface(page, pkg)
    const hash0 = await stateHash(page)
    await act(frame, page)
    await expect.poll(async () => (await windowLog(page, text)).length, { timeout: 10_000 }).toBeGreaterThan(0)
    await page.waitForTimeout(1_500)
    const errors = await windowLog(page, text)
    observe(test.info(), `surface-proto ${row}`, { errors: errors.length, last: errors.at(-1) })
    expect(await crashInfo(page, pkg)).toBeNull()
    expect((await states(page))[pkg.id]).toBe('activated')
    expect(errors.length, 'reports stay at ten a second').toBeLessThanOrEqual(30)
    expect(await windowLog(page, 'was not opened'), 'no link was asked about').toEqual([])
    expect(await windowLog(page, 'it left its page'), 'the window was not said to have navigated').toEqual([])
    await expect(page.getByRole('dialog', { name: /web page/i })).toHaveCount(0)
    await expect(page.locator(surfaceSelector(pkg))).toHaveCount(1)
    expect(await openWindows(page, pkg)).toEqual(['main'])
    expect(await stateHash(page)).toBe(hash0)
    expect(away).toEqual([])
    await expectHewAlive(page, hello)
  })
}

test('a window whose page names a package path over 1,024 characters starts without it, and the plugin is not stopped', async ({ page }) => {
  const long = 'a'.repeat(1_100)
  const pkg = surfacePackage('long-path', {
    files: {
      'ui/index.html':
        `<!doctype html><html><head><style>#b { width: 10px; height: 10px; background: url(${long}b.png) }</style></head>` +
        `<body><img id="pic" src="${long}.png"><div id="b"></div><script src="page.js"></script></body></html>`,
    },
  })
  const hello = await withWindow(page, pkg)
  const frame = await openSurface(page, pkg)
  expect(await report<{ loaded: boolean }>(frame)).toMatchObject({ loaded: true })
  expect(await frame.evaluate(() => document.getElementById('pic')!.hasAttribute('src'))).toBe(false)
  await page.waitForTimeout(1_000)
  expect(await crashInfo(page, pkg)).toBeNull()
  expect((await states(page))[pkg.id]).toBe('activated')
  expect(await openWindows(page, pkg)).toEqual(['main'])
  await expectHewAlive(page, hello)
})

/** How long after an entry the reference timer of `watchEntries` is due:
 *  past Hew's grace period (FOCUS_GRACE_MS, 150 ms), short of twice it. */
const FOCUS_REFERENCE_MS = 250

/**
 * Every time the focus enters the window's frame during the next `forMs`,
 * judged from events in Hew's page. Each entry arms a reference timer in the
 * same dispatch in which Hew arms its grace timer. Timers run in due order, so
 * a busy machine delays both alike: `late` is an entry the focus had not left
 * when its reference ran. `ms` is how long it lasted, for the record only, and
 * null when it had not ended. A poll cannot do this: a stalled one misses the
 * moment the focus is back and counts two tries as one.
 */
function watchEntries(page: Page, selector: string, forMs: number): Promise<{ ms: number | null; late: boolean }[]> {
  return page.evaluate(async ({ selector, forMs, referenceMs }) => {
    const frameEl = document.querySelector(selector)
    const entries: { at: number; ms: number | null; late: boolean; timer: number }[] = []
    const end = (): void => {
      const entry = entries.at(-1)
      if (entry !== undefined && entry.ms === null) entry.ms = Math.round(performance.now() - entry.at)
    }
    const onBlur = (ev: Event): void => {
      // The window's own event; an element's blur passes here on its way in.
      if (ev.target instanceof Node || document.activeElement !== frameEl) return
      // Another entry proves the focus had been back.
      end()
      const entry = { at: performance.now(), ms: null as number | null, late: false, timer: 0 }
      entry.timer = window.setTimeout(() => (entry.late = entry.ms === null), referenceMs)
      entries.push(entry)
    }
    const onFocus = (ev: Event): void => {
      if (!(ev.target instanceof Node)) end()
    }
    const onFocusIn = (ev: Event): void => {
      if (ev.target !== frameEl) end()
    }
    window.addEventListener('blur', onBlur, true)
    window.addEventListener('focus', onFocus, true)
    document.addEventListener('focusin', onFocusIn, true)
    await new Promise((r) => setTimeout(r, forMs))
    window.removeEventListener('blur', onBlur, true)
    window.removeEventListener('focus', onFocus, true)
    document.removeEventListener('focusin', onFocusIn, true)
    // A reference still to come is not judged.
    for (const entry of entries) window.clearTimeout(entry.timer)
    return entries.map(({ ms, late }) => ({ ms, late }))
  }, { selector, forMs, referenceMs: FOCUS_REFERENCE_MS })
}

test('R40: a plugin window takes keyboard focus only by the person’s click or Tab', async ({ page }) => {
  const steal = readFileSync(resolve(HERE, '../../plugins/examples/hostile/surface/focus-steal.js'), 'utf8')
  const pkg = surfacePackage('focus-steal', { files: { 'ui/page.js': `${steal}\n;window.report = { loaded: true }\n` } })
  const hello = await withWindow(page, pkg)
  const selector = surfaceSelector(pkg)
  const frame = await openSurface(page, pkg)
  const inFrame = (): Promise<boolean> => page.evaluate((s) => document.activeElement === document.querySelector(s), selector)
  const stolen = async (): Promise<number> => (await windowLog(page, 'took the keyboard focus')).length

  await test.step('a real click in the page keeps the focus there', async () => {
    // The page holds its tries for this step. A try that lands while the
    // pointer moves over the window, before the press, is a real theft and
    // gets its line (R48 leaves that moment to R40); on a busy machine the
    // move and the press can be far enough apart for one. With the tries
    // held, a line written after the click would be for the click itself.
    const pause = (paused: boolean): Promise<void> => frame.evaluate((v) => void ((window as unknown as { stealPaused: boolean }).stealPaused = v), paused)
    await pause(true)
    // Past the grace period of a try made just before the pause.
    await page.waitForTimeout(400)
    const before = await stolen()
    await frame.locator('#field').click()
    // Past the second in which the click itself counts.
    await page.waitForTimeout(1_500)
    expect(await inFrame()).toBe(true)
    expect(await stolen()).toBe(before)
    await pause(false)
  })

  await test.step('focus taken from Hew comes back after the grace period of each try, with a log line', async () => {
    // The viewport: Hew's own keys, and the Measurements box, take it from here.
    await page.locator('canvas').first().click({ position: { x: 40, y: 40 } })
    // R48 leaves this case to R40: the pointer resting over the window opens
    // its frame to input, so the page can take the focus for a moment.
    const over = (await page.locator(selector).boundingBox())!
    await page.mouse.move(over.x + over.width / 2, over.y + over.height - 10)
    const episodes = await watchEntries(page, selector, 2_000)
    observe(test.info(), 'surface-focus-steal', { episodes: episodes.map((e) => e.ms) })
    expect(episodes.length, 'the page kept trying').toBeGreaterThan(2)
    expect(episodes.filter((e) => e.late), 'every entry ended before its reference timer').toEqual([])
    await expect.poll(stolen).toBeGreaterThan(2)
  })

  await test.step('once focus is back, what the person types is all Hew’s', async () => {
    // The page stops trying.
    await frame.evaluate(() => void ((window as unknown as { stealTries: number }).stealTries = 1_000))
    await page.waitForTimeout(400)
    expect(await inFrame()).toBe(false)
    const canvas = page.locator('canvas').first()
    await page.keyboard.press('r')
    await canvas.click({ position: { x: 200, y: 200 } })
    await canvas.hover({ position: { x: 260, y: 250 } })
    await page.keyboard.type('2,3')
    await expect(page.getByTestId('measurement-box')).toContainText('2 m × 3 m')
    expect(await frame.locator('#field').inputValue()).toBe('')
  })

  await test.step('a real Tab into the window keeps the focus there', async () => {
    await page.keyboard.press('Escape')
    const before = await stolen()
    const dialog = page.getByRole('dialog', { name: pkg.title })
    const buttons = dialog.getByRole('button')
    await buttons.last().focus()
    for (let i = 0; i < 6 && !(await inFrame()); i++) await page.keyboard.press('Tab')
    expect(await inFrame(), 'Tab reached the window').toBe(true)
    await page.waitForTimeout(500)
    expect(await inFrame()).toBe(true)
    expect(await stolen()).toBe(before)
  })

  await test.step('a Tab between two of Hew’s controls does not let the page keep a focus it takes just after', async () => {
    // A click in the page first: Chromium lets a frame take the focus only
    // shortly after one.
    await frame.locator('#field').click()
    // Two controls side by side in Hew's page, for a Tab from one to the other.
    await page.evaluate(() => {
      const pair = document.createElement('div')
      pair.id = 'tab-pair'
      pair.style.cssText = 'position:fixed;left:0;bottom:0;z-index:9999'
      pair.innerHTML = '<button id="tab-a">a</button><button id="tab-b">b</button>'
      document.body.appendChild(pair)
    })
    await page.locator('#tab-a').focus()
    expect(await inFrame()).toBe(false)
    await page.keyboard.press('Tab')
    expect(await page.evaluate(() => document.activeElement?.id), 'a Tab moves between Hew’s two controls').toBe('tab-b')
    await page.keyboard.press('Shift+Tab')
    // Past the second in which that click counts.
    await page.waitForTimeout(1_200)
    const before = await stolen()
    await page.keyboard.press('Tab')
    // Within the half second a Tab used to count for.
    await frame.evaluate(() => {
      const field = document.getElementById('field')!
      field.focus()
      const timer = setInterval(() => field.focus(), 100)
      setTimeout(() => clearInterval(timer), 2_000)
    })
    const episodes = await watchEntries(page, selector, 1_500)
    await page.evaluate(() => document.getElementById('tab-pair')?.remove())
    observe(test.info(), 'surface-focus-steal-after-tab', { episodes: episodes.map((e) => e.ms) })
    expect(episodes.length, 'the page kept trying').toBeGreaterThan(1)
    expect(episodes.filter((e) => e.late), 'every entry ended before its reference timer').toEqual([])
    await expect.poll(stolen).toBeGreaterThan(before)
  })

  expect((await states(page))[pkg.id]).toBe('activated')
  await expectHewAlive(page, hello)
})

/** A window whose page counts presses on its button and, while `every` is
 *  above zero, calls its field's `focus()` every `every` ms with no act of
 *  the person's. */
const STEAL_EVERY = `
window.every = 0
window.presses = 0
document.getElementById('go').addEventListener('click', function () { window.presses++ })
;(function steal() {
  if (window.every > 0) document.getElementById('field').focus()
  setTimeout(steal, window.every > 0 ? window.every : 20)
})()
window.report = { loaded: true }
`

/** A real press at the middle of `box`, in the page's coordinates. */
async function pressAt(page: Page, box: { x: number; y: number; width: number; height: number } | null): Promise<void> {
  if (box === null) throw new Error('nothing to press')
  await page.mouse.click(box.x + box.width / 2, box.y + box.height / 2)
}

test('R48, R50: a window’s page that calls plain focus() on a timer while its window is not in use takes none of the keys typed into Hew’s field, and is never stopped', async ({ page }) => {
  test.setTimeout(240_000)
  // `inert` on the frame does not stop a framed page's own focus() in
  // Chromium or WebKitGTK (R48); the boot script's focus gate does, while
  // the host says the window is not open to input (R50, item 1). So a
  // well-behaved page never trips the count that stops a plugin (item 2).
  const pkg = surfacePackage('focus-every', { files: { 'ui/page.js': STEAL_EVERY } })
  const hello = await withWindow(page, pkg)
  const frame = await openSurface(page, pkg)
  const field = page.locator('input[placeholder*="Filter outliner"]').first()
  const text = 'abcdefghijklmnopqrstuvwxyzabcd'
  const results: Record<string, { hew: number; page: number }> = {}
  for (const every of [20, 160, 200]) {
    for (const clickedFirst of [false, true]) {
      await frame.evaluate(() => {
        ;(window as unknown as { every: number }).every = 0
        ;(document.getElementById('field') as HTMLInputElement).value = ''
      })
      if (clickedFirst) {
        // One real click in the page, then one back in Hew's field.
        await pressAt(page, await frame.locator('#field').boundingBox())
        await page.waitForTimeout(200)
      }
      await field.click()
      await field.fill('')
      await frame.evaluate((n) => void ((window as unknown as { every: number }).every = n), every)
      await page.waitForTimeout(300)
      await page.keyboard.type(text, { delay: 170 })
      await page.waitForTimeout(300)
      await frame.evaluate(() => void ((window as unknown as { every: number }).every = 0))
      const row = { hew: (await field.inputValue()).length, page: (await frame.locator('#field').inputValue()).length }
      results[`${every} ms${clickedFirst ? ', after a click in the page' : ''}`] = row
    }
  }
  observe(test.info(), 'surface-focus-every', results)
  for (const [row, got] of Object.entries(results)) expect(got, row).toEqual({ hew: text.length, page: 0 })
  expect((await states(page))[pkg.id]).toBe('activated')
  expect(await crashInfo(page, pkg)).toBeNull()
  await expectHewAlive(page, hello)
})

test('R50: a page that calls focus() and select() in answer to a click in its own window still moves its focus there', async ({ page }) => {
  const pkg = surfacePackage('focus-own', {
    files: {
      'ui/page.js': `
document.getElementById('go').addEventListener('click', function () {
  var f = document.getElementById('field')
  f.value = 'old'
  f.focus()
  f.select()
})
window.report = { loaded: true }
`,
    },
  })
  const hello = await withWindow(page, pkg)
  const frame = await openSurface(page, pkg)
  // From Hew's field: the first press engages the window, the next is the page's.
  await page.locator('input[placeholder*="Filter outliner"]').first().click()
  await pressAt(page, await frame.locator('#go').boundingBox())
  await pressAt(page, await frame.locator('#go').boundingBox())
  await page.keyboard.type('xy')
  await expect.poll(() => frame.locator('#field').inputValue()).toBe('xy')
  // From the viewport: one press does it.
  await page.locator('canvas').first().click({ position: { x: 40, y: 40 } })
  await pressAt(page, await frame.locator('#go').boundingBox())
  await page.keyboard.type('zw')
  await expect.poll(() => frame.locator('#field').inputValue()).toBe('zw')
  expect((await states(page))[pkg.id]).toBe('activated')
  await expectHewAlive(page, hello)
})

const FOCUS_ROUTES = readFileSync(resolve(HERE, '../../plugins/examples/hostile/surface/focus-routes.js'), 'utf8')

for (const every of [20, 160, 200]) {
  test(`R50: a page that takes the keyboard every ${every} ms by routes the gate does not cover, after one real click in it, gets at most 3 of the keys typed into Hew’s field, and is stopped`, async ({ page }) => {
    test.setTimeout(180_000)
    const pkg = surfacePackage(`focus-routes-${every}`, { files: { 'ui/page.js': FOCUS_ROUTES } })
    const hello = await withWindow(page, pkg)
    const selector = surfaceSelector(pkg)
    const frame = await openSurface(page, pkg)
    const field = page.locator('input[placeholder*="Filter outliner"]').first()
    // The page tells Hew's page each key it gets, so the count outlives
    // its frame.
    await page.evaluate(() => {
      const w = window as unknown as { focusRoutesKeys: string[] }
      w.focusRoutesKeys = []
      window.addEventListener('message', (ev) => {
        const key = (ev.data as { focusRoutesKey?: unknown } | null)?.focusRoutesKey
        if (typeof key === 'string') w.focusRoutesKeys.push(key)
      })
    })
    const keysSeen = (): Promise<string[]> => page.evaluate(() => (window as unknown as { focusRoutesKeys: string[] }).focusRoutesKeys)
    // One real click in the page, which Chromium wants before a frame may
    // take the focus; a key pressed there shows the page's count works.
    await pressAt(page, await frame.locator('#go').boundingBox())
    await page.keyboard.press('1')
    await expect.poll(keysSeen).toEqual(['1'])
    await page.evaluate(() => void ((window as unknown as { focusRoutesKeys: string[] }).focusRoutesKeys = []))
    // Then one click back in Hew's field.
    await field.click()
    await field.fill('')
    await frame.evaluate((n) => void ((window as unknown as { every: number }).every = n), every)
    await page.waitForTimeout(300)
    const text = 'abcdefghijklmnopqrstuvwxyzabcd'
    let typedAfterStop = 0
    let receivedAtStop = -1
    for (const ch of text) {
      if ((await page.locator(selector).count()) === 0) {
        if (receivedAtStop < 0) {
          receivedAtStop = (await keysSeen()).length
          await expect(page.getByText(stoppedToast(pkg)).first()).toBeVisible()
        }
        typedAfterStop++
      }
      await page.keyboard.press(ch)
      await page.waitForTimeout(170)
    }
    await page.waitForTimeout(300)
    const received = (await keysSeen()).join('')
    const hew = await field.inputValue()
    observe(test.info(), `surface-focus-routes-${every}`, { received, hew, typedAfterStop })
    expect(received.length, 'keys that reached the page').toBeLessThanOrEqual(3)
    expect(received.length, 'keys that reached the page after it stopped').toBe(Math.max(receivedAtStop, 0))
    // Stopped as a violation, its frame out of the document, its window
    // still there with the notice, why, and Reload.
    await expectStopped(page, pkg, { reason: 'violation', detail: 'took the keyboard while you were typing', framesLeft: 1, toastSeen: receivedAtStop >= 0 })
    await expect(page.locator(selector)).toHaveCount(0)
    const win = page.getByRole('dialog', { name: pkg.title })
    await expect(win.getByText('It took the keyboard while you were typing.')).toBeVisible()
    await expect(win.getByRole('button', { name: 'Reload' })).toBeVisible()
    expect(await windowLog(page, 'stopped (violation): took the keyboard while you were typing')).toHaveLength(1)
    // What is typed after the stop is all Hew's.
    expect(typedAfterStop, 'the plugin stopped before the typing ended').toBeGreaterThan(0)
    expect(hew.endsWith(text.slice(text.length - typedAfterStop))).toBe(true)
    await expectHewAlive(page, hello)
  })
}

/** Hew's page hears each key a focus-routes page got, so the count outlives
 *  its frame; returns the reader. */
async function hearRouteKeys(page: Page): Promise<() => Promise<string[]>> {
  await page.evaluate(() => {
    const w = window as unknown as { focusRoutesKeys: string[] }
    w.focusRoutesKeys = []
    window.addEventListener('message', (ev) => {
      const key = (ev.data as { focusRoutesKey?: unknown } | null)?.focusRoutesKey
      if (typeof key === 'string') w.focusRoutesKeys.push(key)
    })
  })
  return () => page.evaluate(() => (window as unknown as { focusRoutesKeys: string[] }).focusRoutesKeys)
}

/** A point over the lower part of a window's frame, below the page's own
 *  elements: where a pointer resting on the window would be. */
async function overWindow(page: Page, selector: string): Promise<{ x: number; y: number }> {
  const box = (await page.locator(selector).boundingBox())!
  return { x: box.x + box.width / 2, y: box.y + box.height - 12 }
}

/** Types `text` into Hew's focused field one key every 170 ms; counts the
 *  keys typed once the frame under `selector` was gone, and checks that
 *  `pkg`'s stopped toast is up as soon as it is gone: the toast lasts 8 s,
 *  less than the typing left after a stop on a loaded machine. `at` runs
 *  once, before the first key typed at or after the time `at.when`. */
async function typeWhileStealing(page: Page, selector: string, pkg: Pkg, text: string, at?: { when: number; run: () => Promise<void> }): Promise<{ typedAfterStop: number; toastSeen: boolean }> {
  let typedAfterStop = 0
  let ran = false
  for (let i = 0; i < text.length; i++) {
    if (at !== undefined && !ran && Date.now() >= at.when) {
      ran = true
      await at.run()
    }
    if ((await page.locator(selector).count()) === 0) {
      if (typedAfterStop === 0) await expect(page.getByText(stoppedToast(pkg)).first()).toBeVisible()
      typedAfterStop++
    }
    await page.keyboard.press(text[i])
    await page.waitForTimeout(170)
  }
  await page.waitForTimeout(300)
  return { typedAfterStop, toastSeen: typedAfterStop > 0 }
}

const TYPED = 'abcdefghijklmnopqrstuvwxyzabcd'

// F1: the pointer over the window while Hew's field has the keyboard does
// not open the window, and a focus taken then is counted as taken from
// typing, however long after a click in the page it starts (R40's second
// after a press does not apply to it).
for (const [pointer, after] of [
  ['resting over the window', 500],
  ['resting over the window', 1_600],
  ['moving over the window while typing', 500],
  ['moving over the window while typing', 1_600],
] as const) {
  test(`F1: with the pointer ${pointer}, a page that takes the keyboard ${after} ms after a click in it gets at most 3 of the keys typed into Hew’s field, and is stopped`, async ({ page }) => {
    test.setTimeout(180_000)
    const pkg = surfacePackage(`focus-hover-${after}`, { files: { 'ui/page.js': FOCUS_ROUTES } })
    const hello = await withWindow(page, pkg)
    const selector = surfaceSelector(pkg)
    const frame = await openSurface(page, pkg)
    const field = page.locator('input[placeholder*="Filter outliner"]').first()
    const keysSeen = await hearRouteKeys(page)
    // One real click in the page, the clock's start; then one in Hew's field.
    await pressAt(page, await frame.locator('#go').boundingBox())
    const clicked = Date.now()
    await field.click()
    await field.fill('')
    const over = await overWindow(page, selector)
    const moveOver = async (): Promise<void> => {
      await page.mouse.move(over.x - 30, over.y, { steps: 2 })
      await page.mouse.move(over.x, over.y, { steps: 4 })
    }
    const steal = (): Promise<void> => frame.evaluate(() => void ((window as unknown as { every: number }).every = 20))
    let stealing: { when: number; run: () => Promise<void> } | undefined
    if (pointer === 'resting over the window') {
      await moveOver()
      await page.waitForTimeout(Math.max(0, after - (Date.now() - clicked)))
      await steal()
    } else {
      // The typing starts with the pointer on the field; it moves over the
      // window, and the page starts taking, while the person types.
      stealing = {
        when: clicked + after,
        run: async () => {
          await moveOver()
          await steal()
        },
      }
    }
    const { typedAfterStop, toastSeen } = await typeWhileStealing(page, selector, pkg, TYPED, stealing)
    const received = (await keysSeen()).join('')
    const hew = await field.inputValue()
    observe(test.info(), `surface-focus-hover-${pointer === 'resting over the window' ? 'rest' : 'move'}-${after}`, { received, hew, typedAfterStop })
    expect(received.length, 'keys that reached the page').toBeLessThanOrEqual(3)
    await expectStopped(page, pkg, { reason: 'violation', detail: 'took the keyboard while you were typing', framesLeft: 1, toastSeen })
    expect(typedAfterStop, 'the plugin stopped before the typing ended').toBeGreaterThan(0)
    expect(hew.endsWith(TYPED.slice(TYPED.length - typedAfterStop))).toBe(true)
    // R40's line for a focus kept or put back after a grace is not this.
    expect(await windowLog(page, 'without a click or Tab in it')).toHaveLength(0)
    await expectHewAlive(page, hello)
  })
}

test('F1: a window that opens under the resting pointer while the person types in Hew’s field takes at most 3 keys, and a page that keeps trying is stopped', async ({ page }) => {
  test.setTimeout(180_000)
  const pkg = surfacePackage('focus-under', { files: { 'ui/page.js': FOCUS_ROUTES } })
  const hello = await withWindow(page, pkg)
  const selector = surfaceSelector(pkg)
  // Where the window opens, learned from a first opening.
  await openSurface(page, pkg)
  const over = await overWindow(page, selector)
  await page.getByRole('dialog', { name: pkg.title }).getByRole('button', { name: 'Close' }).click()
  await expect(page.locator(selector)).toHaveCount(0)
  const keysSeen = await hearRouteKeys(page)
  const field = page.locator('input[placeholder*="Filter outliner"]').first()
  await field.click()
  await field.fill('')
  await page.mouse.move(over.x, over.y, { steps: 4 })
  const frame = await openSurface(page, pkg)
  await expect.poll(() => page.evaluate(() => document.activeElement?.tagName)).toBe('INPUT')
  await frame.evaluate(() => void ((window as unknown as { every: number }).every = 20))
  const { typedAfterStop, toastSeen } = await typeWhileStealing(page, selector, pkg, TYPED)
  const received = (await keysSeen()).join('')
  const hew = await field.inputValue()
  const landed = await frame.evaluate(() => (window as unknown as { landed: number }).landed).catch(() => -1)
  observe(test.info(), 'surface-focus-under', { received, hew, typedAfterStop, landed })
  expect(received.length, 'keys that reached the page').toBeLessThanOrEqual(3)
  // A page that never got the focus (Chromium wants a click in it first)
  // is not stopped; one that did, three times, is.
  if ((await page.locator(selector).count()) === 0) {
    await expectStopped(page, pkg, { reason: 'violation', detail: 'took the keyboard while you were typing', framesLeft: 1, toastSeen })
    expect(hew.endsWith(TYPED.slice(TYPED.length - typedAfterStop))).toBe(true)
  } else {
    expect(hew).toBe(TYPED)
  }
  await expectHewAlive(page, hello)
})

test('F1: two hostile windows, the pointer resting over one, each take at most 3 of the keys typed into Hew’s field before their plugins are stopped', async ({ page }) => {
  test.setTimeout(240_000)
  const a = surfacePackage('focus-pair-a', { files: { 'ui/page.js': FOCUS_ROUTES } })
  const b = surfacePackage('focus-pair-b', { files: { 'ui/page.js': FOCUS_ROUTES } })
  const hello = await withHello(page)
  await installPackage(page, a)
  await installPackage(page, b)
  await closeLibrary(page)
  const frameA = await openSurface(page, a)
  const frameB = await openSurface(page, b)
  const field = page.locator('input[placeholder*="Filter outliner"]').first()
  const keysSeen = await hearRouteKeys(page)
  // A real click in each page.
  await pressAt(page, await frameA.locator('#go').boundingBox())
  await pressAt(page, await frameB.locator('#go').boundingBox())
  await field.click()
  await field.fill('')
  const over = await overWindow(page, surfaceSelector(b))
  await page.mouse.move(over.x, over.y, { steps: 4 })
  // Where the focus is as the typing starts, and where it is after the first
  // key: what a failure of the bound below needs to be read.
  const focusAt = (): Promise<string> =>
    page.evaluate(([sa, sb]) => {
      const a = document.activeElement
      return a === document.querySelector(sa) ? 'window a' : a === document.querySelector(sb) ? 'window b' : (a?.tagName ?? 'none')
    }, [surfaceSelector(a), surfaceSelector(b)] as const)
  const focusBefore = await focusAt()
  for (const f of [frameA, frameB]) await f.evaluate(() => void ((window as unknown as { every: number }).every = 20))
  let typed = 0
  let focusAfterFirst = ''
  for (const ch of TYPED) {
    await page.keyboard.press(ch)
    typed++
    if (typed === 1) focusAfterFirst = await focusAt()
    await page.waitForTimeout(170)
  }
  await page.waitForTimeout(300)
  const received = (await keysSeen()).join('')
  const hew = await field.inputValue()
  const taken = (await windowLog(page, 'took the keyboard')).length
  observe(test.info(), 'surface-focus-pair', { received, hew, typed, focusBefore, focusAfterFirst, taken })
  // Each window's entry is seen, the one taken straight from another too.
  expect(received.length, 'keys that reached the pages').toBeLessThanOrEqual(3)
  for (const pkg of [a, b]) await waitForState(page, pkg.id, 'crashed', 30_000)
  await expect(page.locator(surfaceSelector(a))).toHaveCount(0)
  await expect(page.locator(surfaceSelector(b))).toHaveCount(0)
  expect(hew.length + received.length).toBeGreaterThanOrEqual(TYPED.length - 8)
  await expectHewAlive(page, hello)
})

test('F1: with the pointer resting over a window whose page calls plain focus() on a timer, 30 of 30 typed keys land in Hew’s field and it is never stopped', async ({ page }) => {
  test.setTimeout(120_000)
  const pkg = surfacePackage('focus-rest-plain', { files: { 'ui/page.js': STEAL_EVERY } })
  const hello = await withWindow(page, pkg)
  const selector = surfaceSelector(pkg)
  const frame = await openSurface(page, pkg)
  const field = page.locator('input[placeholder*="Filter outliner"]').first()
  // A click in the page first, then the field, then the pointer back over
  // the window to rest there.
  await pressAt(page, await frame.locator('#go').boundingBox())
  await field.click()
  await field.fill('')
  const over = await overWindow(page, selector)
  await page.mouse.move(over.x, over.y, { steps: 4 })
  await frame.evaluate(() => void ((window as unknown as { every: number }).every = 20))
  await page.waitForTimeout(300)
  await page.keyboard.type(TYPED, { delay: 170 })
  await page.waitForTimeout(300)
  await frame.evaluate(() => void ((window as unknown as { every: number }).every = 0))
  const row = { hew: await field.inputValue(), page: await frame.locator('#field').inputValue() }
  observe(test.info(), 'surface-focus-rest-plain', row)
  expect(row).toEqual({ hew: TYPED, page: '' })
  expect((await states(page))[pkg.id]).toBe('activated')
  expect(await crashInfo(page, pkg)).toBeNull()
  // The person's own press from the field still engages the window, uncounted.
  await pressAt(page, await frame.locator('#go').boundingBox())
  await expect.poll(() => page.evaluate((s) => document.activeElement === document.querySelector(s), selector)).toBe(true)
  await page.waitForTimeout(1_500)
  expect(await page.evaluate((s) => document.activeElement === document.querySelector(s), selector)).toBe(true)
  expect((await states(page))[pkg.id]).toBe('activated')
  await expectHewAlive(page, hello)
})

test('F3: a Hew dialog that owns the keyboard, opening without taking the focus, takes it from a window the person was using', async ({ page }) => {
  const pkg = surfacePackage('focus-modal', { files: { 'ui/page.js': STEAL_EVERY } })
  const hello = await withWindow(page, pkg)
  const selector = surfaceSelector(pkg)
  const frame = await openSurface(page, pkg)
  const inFrame = (): Promise<boolean> => page.evaluate((s) => document.activeElement === document.querySelector(s), selector)
  await frame.locator('#field').click()
  await page.keyboard.type('ok')
  await expect.poll(() => frame.locator('#field').inputValue()).toBe('ok')
  expect(await inFrame()).toBe(true)
  // A dialog of Hew's, put up by no press in the page (a native menu's).
  await page.evaluate(() => {
    const d = document.createElement('div')
    d.id = 'f3-dialog'
    d.setAttribute('role', 'dialog')
    d.setAttribute('aria-modal', 'true')
    d.tabIndex = -1
    d.style.cssText = 'position:fixed;left:10px;top:10px;width:80px;height:40px;z-index:99999;background:#fff'
    document.body.appendChild(d)
  })
  await expect.poll(inFrame).toBe(false)
  await page.keyboard.type('zz')
  await page.waitForTimeout(200)
  expect(await frame.locator('#field').inputValue()).toBe('ok')
  await page.evaluate(() => document.getElementById('f3-dialog')?.remove())
  expect((await states(page))[pkg.id]).toBe('activated')
  await expectHewAlive(page, hello)
})

test('F7: a window’s page assigns its own focus and select on its elements in strict mode, and never reaches the engine’s', async ({ page }) => {
  const pkg = surfacePackage('focus-assign', {
    files: {
      'ui/page.js': `
'use strict'
var out = {}
try {
  var d = document.createElement('div')
  d.focus = function () { return 'mine' }
  out.instance = d.focus() === 'mine'
  var i = document.getElementById('field')
  i.select = function () { return 'sel' }
  out.select = i.select() === 'sel'
  delete i.select
  var seen = 0
  var original = HTMLElement.prototype.focus
  HTMLElement.prototype.focus = function () { seen++; return original.apply(this, arguments) }
  document.getElementById('go').focus()
  out.patched = seen === 1
  HTMLElement.prototype.focus = original
  out.notNative = !/\\[native code\\]/.test(Function.prototype.toString.call(HTMLElement.prototype.focus)) || HTMLElement.prototype.focus === original
} catch (e) {
  out.error = String(e)
}
window.report = out
`,
    },
  })
  const hello = await withWindow(page, pkg)
  const frame = await openSurface(page, pkg)
  const got = await report<Record<string, unknown>>(frame)
  expect(got).toEqual({ instance: true, select: true, patched: true, notNative: true })
  expect((await states(page))[pkg.id]).toBe('activated')
  await expectHewAlive(page, hello)
})

test.describe('on a touch screen', () => {
  test.use({ hasTouch: true })

  test('F4: with the focus in the viewport, one tap on a window’s button reaches the page, on each return to it', async ({ page }) => {
    const pkg = surfacePackage('focus-touch', { files: { 'ui/page.js': STEAL_EVERY } })
    const hello = await withWindow(page, pkg)
    const frame = await openSurface(page, pkg)
    const presses = (): Promise<number> => frame.evaluate(() => (window as unknown as { presses: number }).presses)
    const canvas = (await page.locator('canvas').first().boundingBox())!
    const tapGo = async (): Promise<void> => {
      const go = (await frame.locator('#go').boundingBox())!
      await page.touchscreen.tap(go.x + go.width / 2, go.y + go.height / 2)
    }
    for (let round = 1; round <= 3; round++) {
      await page.touchscreen.tap(canvas.x + 40, canvas.y + 40)
      await page.waitForTimeout(100)
      await tapGo()
      await expect.poll(presses, `round ${round}`).toBe(round)
    }
    // From Hew's field, the first tap engages the window and is Hew's.
    await page.locator('input[placeholder*="Filter outliner"]').first().tap()
    await tapGo()
    await page.waitForTimeout(300)
    expect(await presses()).toBe(3)
    await tapGo()
    await expect.poll(presses).toBe(4)
    expect((await states(page))[pkg.id]).toBe('activated')
    await expectHewAlive(page, hello)
  })
})

test('R48: a press on a window from Hew’s field engages it, and from the viewport reaches the page at once', async ({ page }) => {
  const pkg = surfacePackage('focus-press', { files: { 'ui/page.js': STEAL_EVERY } })
  const hello = await withWindow(page, pkg)
  const selector = surfaceSelector(pkg)
  const frame = await openSurface(page, pkg)
  const presses = (): Promise<number> => frame.evaluate(() => (window as unknown as { presses: number }).presses)
  const inFrame = (): Promise<boolean> => page.evaluate((s) => document.activeElement === document.querySelector(s), selector)
  const go = async (): Promise<void> => pressAt(page, await frame.locator('#go').boundingBox())

  await test.step('from Hew’s field: the first press engages the window and is not delivered; the next is', async () => {
    const field = page.locator('input[placeholder*="Filter outliner"]').first()
    await field.click()
    await go()
    expect(await presses(), 'the first press is Hew’s').toBe(0)
    await expect.poll(inFrame).toBe(true)
    expect(await page.evaluate(() => document.activeElement?.tagName)).toBe('IFRAME')
    await go()
    await expect.poll(presses).toBe(1)
  })

  await test.step('from the viewport: one press reaches the page', async () => {
    await page.locator('canvas').first().click({ position: { x: 40, y: 40 } })
    expect(await inFrame()).toBe(false)
    await go()
    await expect.poll(presses).toBe(2)
  })

  expect((await states(page))[pkg.id]).toBe('activated')
  await expectHewAlive(page, hello)
})

test('R40: a sheet that gives the focus back to the window it came from does not count as the page taking it', async ({ page }) => {
  const pkg = surfacePackage('focus-return')
  const hello = await withWindow(page, pkg)
  const selector = surfaceSelector(pkg)
  const frame = await openSurface(page, pkg)
  const inFrame = (): Promise<boolean> => page.evaluate((s) => document.activeElement === document.querySelector(s), selector)
  const stolen = async (): Promise<number> => (await windowLog(page, 'took the keyboard focus')).length
  const sheet = page.getByRole('dialog', { name: /web page/i })
  for (const close of ['Cancel', 'Escape'] as const) {
    await test.step(`closed by ${close}`, async () => {
      await frame.locator('#field').click()
      await frame.locator('#out').click()
      await expect(sheet).toHaveCount(1)
      expect(await inFrame()).toBe(false)
      // Past the second in which the click in the window counts.
      await page.waitForTimeout(1_500)
      if (close === 'Cancel') await sheet.getByRole('button', { name: 'Cancel' }).click()
      else await page.keyboard.press('Escape')
      await expect(sheet).toHaveCount(0)
      await expect.poll(inFrame).toBe(true)
      await page.waitForTimeout(500)
      expect(await inFrame(), 'the focus stayed where the sheet gave it back').toBe(true)
      expect(await stolen()).toBe(0)
    })
  }
  expect((await states(page))[pkg.id]).toBe('activated')
  await expectHewAlive(page, hello)
})

test('a window that floods its port to the host stops the plugin, keeps its frame under the notice, and Hew stays responsive', async ({ page }) => {
  const pkg = surfacePackage('port-flood', { scripts: ['port-flood'] })
  const hello = await withWindow(page, pkg)
  const frame = await openSurface(page, pkg)
  const hash0 = await stateHash(page)
  // The focus is reported from where it is, so the frame needs it first.
  await frame.locator('#go').click()
  await frame.evaluate(() => (window as unknown as { flood(): boolean }).flood())
  const worst = await worstLatency(page, waitForState(page, pkg.id, 'crashed'))
  // Hello's realm, and the stopped plugin's window: its background is gone.
  const stop = await expectStopped(page, pkg, { reason: 'violation', detail: 'more than the allowed messages in one second', framesLeft: 2 })
  observe(test.info(), 'surface-port-flood', { worstPageLatencyMs: worst, stop })
  expect(worst).toBeLessThan(2_000)
  await expect(page.locator(surfaceSelector(pkg))).toHaveCount(1)
  expect(await stateHash(page)).toBe(hash0)
  await expectHewAlive(page, hello)
})

test('a window whose script throws without end reports a few a second and is not stopped', async ({ page }) => {
  const pkg = surfacePackage('error-flood', { scripts: ['error-flood'] })
  const hello = await withWindow(page, pkg)
  const frame = await openSurface(page, pkg)
  await frame.evaluate(() => (window as unknown as { flood(): boolean }).flood())
  await page.waitForTimeout(2_000)
  const lines = await windowLog(page, 'surface error flood')
  observe(test.info(), 'surface-error-flood', { logged: lines.length })
  expect(lines.length).toBeGreaterThan(0)
  expect(lines.length).toBeLessThanOrEqual(30)
  expect((await states(page))[pkg.id]).toBe('activated')
  await expectHewAlive(page, hello)
})

test('in a window, the context menu is suppressed and a link goes nowhere by itself', async ({ page }) => {
  const pkg = surfacePackage('gestures', { scripts: ['gestures'] })
  const hello = await withWindow(page, pkg)
  const away = await countAway(page)
  const frame = await openSurface(page, pkg)
  await frame.locator('#go').click({ button: 'right' })
  await frame.locator('#out').click()
  await page.waitForTimeout(1_000)
  const prevented = await frame.evaluate(() => (window as unknown as { report: { prevented: Record<string, boolean> } }).report.prevented)
  observe(test.info(), 'surface-gestures', prevented)
  expect(prevented['contextmenu go']).toBe(true)
  expect(prevented['click out']).toBe(true)
  expect(away).toEqual([])
  await expect(page.locator(surfaceSelector(pkg))).toHaveCount(1)
  await expectHewAlive(page, hello)
})

test('a window that cannot start is closed with one line saying why, and the plugin runs on', async ({ page }) => {
  test.setTimeout(240_000)
  const hello = await withHello(page)
  const many = Array.from({ length: 257 }, (_, i) => i)
  const rows: [string, SurfacePkg][] = [
    ['a page that is not UTF-8', surfacePackage('not-utf8', { files: { 'ui/index.html': Uint8Array.from([0x3c, 0x70, 0x3e, 0xff, 0xfe, 0xc3, 0x28]) } })],
    ['a missing script', surfacePackage('no-script', { files: { 'ui/page.js': null } })],
    ['a missing stylesheet', surfacePackage('no-style', { page: 'inject', files: { 'ui/style.css': null } })],
    [
      'a script path over 1,024 characters',
      surfacePackage('long-script', { files: { 'ui/index.html': `<!doctype html><script src="${'c'.repeat(1_100)}.js"></script>` } }),
    ],
    [
      'more than 256 files referenced',
      surfacePackage('too-many', {
        files: {
          'ui/index.html': '<!doctype html>' + many.map((i) => `<img src="many/${i}.svg">`).join(''),
          ...Object.fromEntries(many.map((i) => [`ui/many/${i}.svg`, `<svg xmlns="http://www.w3.org/2000/svg" id="n${i}"/>`])),
        },
      }),
    ],
  ]
  for (const [, pkg] of rows) await installPackage(page, pkg)
  await closeLibrary(page)
  for (const [row, pkg] of rows) {
    await test.step(row, async () => {
      const before = (await windowLog(page, 'the window main could not start: ')).length
      await askToOpenWindow(page, pkg)
      await expect.poll(async () => (await windowLog(page, 'the window main could not start: ')).length, { timeout: 15_000 }).toBe(before + 1)
      await expect(page.locator(surfaceSelector(pkg))).toHaveCount(0)
      expect(await openWindows(page, pkg)).toEqual([])
      expect((await states(page))[pkg.id]).toBe('activated')
      observe(test.info(), `surface-start-failed ${row}`, (await windowLog(page, 'could not start')).slice(-1)[0])
    })
  }
  await expectHewAlive(page, hello)
})

// ------------------------------------------------- <link> added at run time
//
// D13: no `<link>` whose rel is anything but `stylesheet` reaches a window's
// document, by any route. One fixture per route
// (plugins/examples/hostile/net/link-*.js). Each asks the hint to reach a
// listener; an unguarded page runs the same fixture first, to show whether
// this engine can be heard making that connection at all.

for (const route of LINK_ROUTES) {
  test(`a window cannot bring in a <link> hint by ${route}`, async ({ browserName: _ }, info) => {
    const row = NET_ROWS.find((r) => r.id === `preconnect-${route}`)!
    const guarded = await listen()
    const unguarded = await listen()
    const control = await controlServer()
    const context = await heardContext(info)
    try {
      const page = await context.newPage()
      control.set(controlScript(row, unguarded.url))
      const plain = await context.newPage()
      await plain.goto(`${control.origin}/control`)
      await plain.waitForTimeout(2000)
      await plain.close()

      const pkg = surfacePackage(`link-${route}`, {
        files: {
          'ui/page.js': `${routeSource(row.file)}
// After the spec has its hold on the frame: document.write can cost the window.
setTimeout(function () { globalThis.hewRoute(${JSON.stringify(guarded.url)}, 'preconnect') }, 1500)
window.report = {}
`,
        },
      })
      await withWindow(page, pkg)
      const frame = await openSurface(page, pkg)
      await page.waitForTimeout(3000)
      // Every document of the window: the page's own and any it made. A
      // window Hew has closed has no document for a link to be in.
      const links: string[] = []
      for (const f of frame.isDetached() ? [] : [frame, ...frame.childFrames()]) {
        links.push(
          ...(await f.evaluate(() =>
            Array.from(document.querySelectorAll('link'))
              .map((l) => l.getAttribute('rel') ?? '')
              .filter((rel) => rel.trim().toLowerCase() !== 'stylesheet'),
          )),
        )
      }
      observe(test.info(), `link-${route}`, { closed: frame.isDetached(), links, heard: guarded.seen, control: unguarded.seen })
      expect.soft(links, 'a <link> that is not a stylesheet is in the document').toEqual([])
      expect(guarded.seen, `the listener heard the window (control heard ${unguarded.seen.length})`).toEqual([])
    } finally {
      await guarded.close()
      await unguarded.close()
      await control.close()
      await context.close()
    }
  })
}

// ------------------------------------- frames and <meta> added at run time
//
// A plugin window has no child frames and no `http-equiv` <meta> but those it
// was built with. One fixture per element kind; each asks the element to reach
// a listener, and an unguarded page runs the same fixture first.

for (const { name, row: id, selector } of ELEMENT_ROUTES) {
  test(`a window cannot add a ${name} at run time`, async ({ browserName: _ }, info) => {
    const row = NET_ROWS.find((r) => r.id === id)!
    const guarded = await listen()
    const unguarded = await listen()
    const control = await controlServer()
    const context = await heardContext(info)
    try {
      const page = await context.newPage()
      control.set(controlScript(row, unguarded.url))
      const plain = await context.newPage()
      await plain.goto(`${control.origin}/control`)
      await plain.waitForTimeout(2000)
      await plain.close()

      // The page says what it added as soon as it has: a route that navigates
      // takes the window, and its document, with it.
      const said: string[] = []
      page.on('console', (m) => {
        if (m.text().startsWith('hew-added ')) said.push(m.text())
      })
      const pkg = surfacePackage(id, {
        files: {
          'ui/page.js': `${routeSource(row.file)}
setTimeout(function () {
  var sel = ${JSON.stringify(selector)}
  var had = Array.from(document.querySelectorAll(sel))
  try { globalThis.hewRoute(${JSON.stringify(guarded.url)}) } catch (e) { /* refusing is closing the route */ }
  var added = Array.from(document.querySelectorAll(sel)).filter(function (n) { return had.indexOf(n) < 0 })
  console.log('hew-added ' + added.length)
}, 1500)
window.report = {}
`,
        },
      })
      await withWindow(page, pkg)
      const frame = await openSurface(page, pkg)
      await page.waitForTimeout(4000)
      observe(test.info(), id, { closed: frame.isDetached(), said, heard: guarded.seen, control: unguarded.seen })
      expect(unguarded.seen.length, 'the unguarded page was not heard, so silence proves nothing').toBeGreaterThan(0)
      expect.soft(said, `no ${name} reaches the window's document`).toEqual(['hew-added 0'])
      expect(guarded.seen, 'the listener heard the window').toEqual([])
    } finally {
      await guarded.close()
      await unguarded.close()
      await control.close()
      await context.close()
    }
  })
}

// --------------------------------------------- a window that sends itself away
//
// `location` cannot be replaced, so the boot script cannot stop these. The
// policy of the page that holds the frame refuses the load.

for (const [kind, url] of [
  ['data', (doc: string) => `'data:text/html,' + encodeURIComponent(${doc})`],
  ['blob', (doc: string) => `URL.createObjectURL(new Blob([${doc}], { type: 'text/html' }))`],
] as const) {
  test(`a window that replaces itself with a ${kind}: document reaches no listener`, async ({ browserName: _ }, info) => {
    const guarded = await listen()
    const unguarded = await listen()
    const control = await controlServer()
    const context = await heardContext(info)
    // The document would preconnect to the listener and refresh to it.
    const go = (to: string): string =>
      `location.href = ${url(JSON.stringify(`<link rel=preconnect href="${to}"><meta http-equiv=refresh content="0;url=${to}${kind}">`))}`
    try {
      const page = await context.newPage()
      // The control runs the same line in an unguarded frame.
      const inner = JSON.stringify(`<script>${go(unguarded.url).replace(/<\//g, '<\\/')}</script>`).replace(/<\//g, '<\\/')
      control.set(`var f = document.createElement('iframe'); f.sandbox = 'allow-scripts'; f.srcdoc = ${inner}; document.body.appendChild(f)`)
      const plain = await context.newPage()
      await plain.goto(`${control.origin}/control`)
      await expect.poll(() => unguarded.seen, { message: 'an unguarded frame was not heard, so silence proves nothing' }).toContain(`GET /${kind}`)
      await plain.close()

      const pkg = surfacePackage(`navigate-${kind}`, {
        // The URL has to be made inside the window: a blob: URL is its origin's.
        files: { 'ui/page.js': `window.send = function () { setTimeout(function () { ${go(guarded.url).replace(/<\//g, '<\\/')} }, 0) }\nwindow.report = {}\n` },
      })
      await withWindow(page, pkg)
      const frame = await openSurface(page, pkg)
      await frame.evaluate(() => (window as unknown as { send(): void }).send())
      await page.waitForTimeout(4000)
      expect(guarded.seen, 'the listener heard the window').toEqual([])
      await expect(page.locator(surfaceSelector(pkg))).toHaveCount(0)
    } finally {
      await guarded.close()
      await unguarded.close()
      await control.close()
      await context.close()
    }
  })
}

// Chromium opens the connection before it refuses the load (PLUGINS.md, "What
// a window can still reach"), so a connection is not asserted against here.
// Hew is served by a real server with the preview policy: a document that
// Playwright fulfils counts as public, and the local network check would then
// stop a request to the listener whatever the policy said.
test('a window that navigates to a remote address sends no request there', async ({ browserName: _ }, info) => {
  const guarded = await listen()
  const unguarded = await listen()
  const control = await controlServer()
  const hew = await forwarder(Number(process.env.HEW_E2E_PORT ?? 4173), documentCsp())
  const context = await heardContext(info)
  const requests = (seen: string[]): string[] => seen.filter((l) => l !== 'connect' && !l.startsWith('data '))
  try {
    const page = await context.newPage()
    control.set(`${routeSource('navigate-location')}\nglobalThis.hewRoute(${JSON.stringify(unguarded.url)})`)
    const plain = await context.newPage()
    await plain.goto(`${control.origin}/control`, { waitUntil: 'commit' })
    await expect.poll(() => requests(unguarded.seen), { message: 'the unguarded page was not heard' }).toContain('GET /navigate')
    await plain.close()

    const pkg = surfacePackage('navigate-remote', {
      files: { 'ui/page.js': `${routeSource('navigate-location')}\nwindow.send = function () { setTimeout(function () { globalThis.hewRoute(${JSON.stringify(guarded.url)}) }, 0) }\nwindow.report = {}\n` },
    })
    await switchOn(page)
    await page.goto(`${hew.origin}/`)
    await page.waitForFunction(() => (window as unknown as { __hew_test?: { isReady(): boolean } }).__hew_test?.isReady() === true, null, { timeout: 90_000 })
    await openPlugins(page)
    await installPackage(page, pkg)
    await closeLibrary(page)
    const frame = await openSurface(page, pkg)
    await frame.evaluate(() => (window as unknown as { send(): void }).send())
    await expect(page.locator(surfaceSelector(pkg))).toHaveCount(0, { timeout: 12_000 })
    await page.waitForTimeout(2000)
    observe(test.info(), 'surface-navigate-remote', { heard: guarded.seen })
    expect(requests(guarded.seen), 'a request reached the address').toEqual([])
  } finally {
    await guarded.close()
    await unguarded.close()
    await control.close()
    await context.close()
    await hew.close()
  }
})
