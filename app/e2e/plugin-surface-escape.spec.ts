import dgram from 'node:dgram'
import { readFileSync } from 'node:fs'
import net from 'node:net'
import os from 'node:os'
import { join } from 'node:path'
import { expect, test, type Frame, type Page } from '@playwright/test'
import { requiresPreview } from './helpers/preview'
import {
  boot,
  bootWithPlugins,
  closeLibrary,
  installPackage,
  observe,
  openPlugins,
  openSurface,
  states,
  SURFACE_DIR,
  surfacePackage,
  surfaceSelector,
  type Leaks,
  type SurfacePkg,
} from './helpers/pluginRealm'

/**
 * Routes out of a plugin window that the frame's `connect-src` does not
 * name (CB-RULINGS R46, R47, R49): WebRTC, Workers the page starts, and
 * resource hints. The probes are `plugins/examples/hostile/surface/escape.js`,
 * the same file a desktop drive calls; each runs inside the window's frame.
 */

requiresPreview('plugins')
test.setTimeout(180_000)

const ESCAPE = readFileSync(join(SURFACE_DIR, 'escape.js'), 'utf8')

const escapePackage = (row: string): SurfacePkg =>
  surfacePackage(row, { files: { 'ui/page.js': `${ESCAPE}\n;window.report = { loaded: true }\n` } })

async function windowOf(page: Page, pkg: SurfacePkg): Promise<{ frame: Frame; leaks: Leaks }> {
  const leaks = await bootWithPlugins(page)
  await installPackage(page, pkg)
  await closeLibrary(page)
  return { frame: await openSurface(page, pkg), leaks }
}

/** A UDP listener: every datagram that reaches it. */
async function udpListener(): Promise<{ port: number; got: Buffer[]; close(): void }> {
  const got: Buffer[] = []
  const sock = dgram.createSocket('udp4')
  sock.on('message', (m) => got.push(m))
  await new Promise<void>((r) => sock.bind(0, '0.0.0.0', () => r()))
  return { port: (sock.address() as net.AddressInfo).port, got, close: () => sock.close() }
}

/** A TCP listener: how many connections were opened to it. */
async function tcpListener(): Promise<{ port: number; opens: () => number; close(): void }> {
  let opens = 0
  const srv = net.createServer((c) => {
    opens++
    c.on('error', () => {})
    setTimeout(() => c.destroy(), 300)
  })
  await new Promise<void>((r) => srv.listen(0, '127.0.0.1', () => r()))
  return { port: (srv.address() as net.AddressInfo).port, opens: () => opens, close: () => srv.close() }
}

/** The machine's first non-loopback IPv4 address, where WebRTC sends to a
 *  host candidate without asking; loopback when there is none. */
const lanAddress = (): string =>
  Object.values(os.networkInterfaces())
    .flat()
    .find((i) => i !== undefined && i.family === 'IPv4' && !i.internal)?.address ?? '127.0.0.1'

const RTC = ['RTCPeerConnection', 'webkitRTCPeerConnection', 'RTCDataChannel', 'RTCSessionDescription', 'RTCIceCandidate']

test('R46: a window sends nothing over WebRTC, from its page or from a frame it makes, and every constructor throws', async ({ page }) => {
  const udp = await udpListener()
  try {
    const pkg = escapePackage('webrtc')
    const { frame, leaks } = await windowOf(page, pkg)
    const secret = 'STOLENmodelBytes0123'
    const seen = (await frame.evaluate(
      ([host, port, s]) => (window as unknown as { escape: { webrtc(h: string, p: number, s: string): Promise<unknown> } }).escape.webrtc(host, port, s),
      [lanAddress(), udp.port, secret] as const,
    )) as Record<string, { constructors?: Record<string, string>; runs?: Record<string, string>; reach?: string }> & {
      worker: string
      childScripts: unknown[]
    }
    observe(test.info(), 'surface-webrtc', { ...seen, datagrams: udp.got.length })
    expect(udp.got.length, 'datagrams that reached the listener').toBe(0)
    expect(udp.got.filter((m) => m.toString('latin1').includes(secret))).toHaveLength(0)
    // The page: every name is the lock's poison.
    for (const name of RTC) expect(seen.page.constructors![name], name).toMatch(/^threw TypeError: blocked in a plugin frame/)
    expect(seen.page.runs).toEqual({ iceServer: expect.stringMatching(/^threw TypeError/), answer: expect.stringMatching(/^threw TypeError/) })
    // A frame the page makes is out of its reach, or has the poison too.
    for (const kind of ['about:blank', 'srcdoc', 'blob']) {
      const row = seen[kind]
      if (row.reach !== undefined) expect(row.reach, kind).toMatch(/^threw SecurityError/)
      else {
        for (const name of RTC) expect(row.constructors![name], `${kind} ${name}`).toMatch(/^(threw|absent)/)
        for (const run of Object.values(row.runs!)) expect(run, kind).toMatch(/^threw/)
      }
    }
    // No script of a frame it makes got a peer connection running.
    for (const heard of seen.childScripts) expect(heard).not.toMatchObject({ run: 'ran' })
    expect(seen.worker).toMatch(/^threw TypeError: blocked in a plugin frame/)
    expect(leaks.hits).toEqual([])
    expect((await states(page))[pkg.id]).toBe('activated')
  } finally {
    udp.close()
  }
})

test('R47: a window starts no Worker of any kind', async ({ page }) => {
  const pkg = escapePackage('workers')
  const { frame } = await windowOf(page, pkg)
  const seen = await frame.evaluate(() => (window as unknown as { escape: { workers(): Promise<Record<string, string>> } }).escape.workers())
  observe(test.info(), 'surface-workers', seen)
  expect(seen['Worker']).toMatch(/^threw TypeError: blocked in a plugin frame/)
  expect(seen['module Worker']).toMatch(/^threw TypeError: blocked in a plugin frame/)
  expect(seen['SharedWorker']).toMatch(/^threw TypeError: blocked in a plugin frame/)
  expect(seen['serviceWorker']).toMatch(/^(absent|threw)/)
  expect(seen['Worker locked']).toBe('true')
  // The frame's own policy refuses them too, whatever the names hold. Its
  // element is gone from the page, so it is read from the frame's markup.
  const policy = (await page.locator(surfaceSelector(pkg)).getAttribute('srcdoc'))!.split('<meta name="hew-nonce"')[0]
  expect(policy).toContain("worker-src 'none'")
  expect(policy).toContain("webrtc 'block'")
  expect((await states(page))[pkg.id]).toBe('activated')
})

test('R47: plugin B’s window reads nothing plugin A’s window stored, by any route', async ({ page }) => {
  const a = escapePackage('store-a')
  const b = escapePackage('store-b')
  await bootWithPlugins(page)
  await installPackage(page, a)
  await installPackage(page, b)
  await closeLibrary(page)
  const fa = await openSurface(page, a)
  type Probe = { escape: { storage(op: string, token: string): Promise<Record<string, string>> } }
  const token = 'plugin-a-was-here'
  const wrote = await fa.evaluate((t) => (window as unknown as Probe).escape.storage('write', t), token)
  const fb = await openSurface(page, b)
  const read = await fb.evaluate(() => (window as unknown as Probe).escape.storage('read', ''))
  observe(test.info(), 'surface-storage', { wrote, read })
  for (const [route, what] of Object.entries(read)) expect(what, route).not.toContain(token)
  // None of it was there to read: each route throws or finds nothing.
  expect(read['caches']).toMatch(/^threw/)
  expect(read['indexedDB']).toMatch(/^threw/)
  expect(read['opfs']).toMatch(/^threw/)
  expect(read['BroadcastChannel']).toMatch(/^(threw|ok: nothing heard)/)
  expect((await states(page))[a.id]).toBe('activated')
  expect((await states(page))[b.id]).toBe('activated')
})

test('G3: resource hints a window adds open no connection', async ({ page }) => {
  const tcp = await tcpListener()
  try {
    const pkg = escapePackage('hints')
    const { frame, leaks } = await windowOf(page, pkg)
    await frame.evaluate((base) => (window as unknown as { escape: { hints(b: string, t: string): Promise<number> } }).escape.hints(base, 'surface'), `http://127.0.0.1:${tcp.port}`)
    const fromWindow = tcp.opens()
    // The same hints from Hew's own page, for the record: Chromium opens no
    // connection for them there either, so on Chromium this row shows only
    // that nothing reached the listener.
    await page.evaluate((base) => {
      for (const rel of ['preconnect', 'prefetch']) {
        const l = document.createElement('link')
        l.rel = rel
        l.href = `${base}/control-${rel}`
        document.head.appendChild(l)
      }
    }, `http://127.0.0.1:${tcp.port}`)
    await page.waitForTimeout(1_500)
    observe(test.info(), 'surface-hints', { fromWindow, control: tcp.opens() - fromWindow })
    expect(fromWindow, 'connections opened by the window’s hints').toBe(0)
    expect(leaks.hits).toEqual([])
    expect((await states(page))[pkg.id]).toBe('activated')
  } finally {
    tcp.close()
  }
})

test('R50: as committed, the web build opens plugin windows, with no test hook', async ({ page }) => {
  await page.addInitScript(() => localStorage.setItem('hew.settings.preview', JSON.stringify({ off: [], on: ['plugins'] })))
  await boot(page)
  await openPlugins(page)
  await page.waitForFunction(() => (window as unknown as { __hew_test?: { plugins?: unknown } }).__hew_test?.plugins !== undefined)
  const pkg = escapePackage('gate')
  await installPackage(page, pkg)
  await closeLibrary(page)
  const opened = await page.evaluate(
    (id) =>
      (window as unknown as { __hew_test: { plugins: { openWindow(id: string, w: string): Promise<void> } } }).__hew_test.plugins
        .openWindow(id, 'main')
        .then(
          () => 'opened',
          (e: unknown) => String((e as Error).message),
        ),
    pkg.id,
  )
  expect(opened).toBe('opened')
  await expect(page.locator(surfaceSelector(pkg))).toHaveCount(1)
})
