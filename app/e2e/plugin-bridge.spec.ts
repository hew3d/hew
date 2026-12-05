import { readFileSync } from 'node:fs'
import { dirname, resolve } from 'node:path'
import { fileURLToPath } from 'node:url'
import { expect, test, type Frame, type Page } from '@playwright/test'
import { requiresPreview } from './helpers/preview'
import {
  askToOpenWindow,
  bootWithPlugins,
  closeSettings,
  crashInfo,
  examplePackage,
  installPackage,
  logLines,
  observe,
  surfaceSelector,
  type Leaks,
  type SurfacePkg,
} from './helpers/pluginRealm'

/**
 * The desktop shell's bridge in plugin frames, modeled in the browser. On
 * Windows the webview puts the shell's bridge into every frame, and five of
 * its globals cannot be removed; the boot script's step 0 and the shell's
 * all-frames guard (preview builds) make the rest inert
 * (sdk/plugin/src/frameLock.ts). Here an init script installs a copy of
 * that bridge (Tauri's invoke path, from the shell's vendored sources, with
 * the same descriptors) into every frame but the top one, before any of
 * the frame's scripts, as the webview does; its raw channel reports to the
 * test. The surface-bridge fixture (plugins/examples/hostile/surface-bridge)
 * then runs every row it can from a plugin's own code and shows a table.
 */

requiresPreview('plugins')
test.setTimeout(180_000)

const HERE = dirname(fileURLToPath(import.meta.url))
const GUARD = readFileSync(resolve(HERE, '../../shells/tauri/src-tauri/src/preview_only/frame_guard.js'), 'utf8')
const TITLE = 'Surface Bridge Test'
const FAKE_KEY = 'R33fakeKEY+012345678'

/** Runs in every frame before its own scripts: the shell's bridge, as Tauri
 *  2.12 and wry 0.57 define it on Windows. `fixHeaders` first fixes
 *  `Headers` in place, a lock the boot script then cannot make. */
function fakeBridge(key: string, fixHeaders: boolean): void {
  if (window === window.top) return
  const w = window as unknown as Record<string, unknown> & { chrome?: Record<string, unknown> }
  const sinkAtStart = w.__r33Sink as ((s: string) => void) | undefined
  const send = (s: unknown): void => {
    const sink = sinkAtStart ?? (w.__r33Sink as ((s: string) => void) | undefined)
    if (sink) sink(String(s).slice(0, 400))
  }
  const def = (o: object, k: string, value: unknown): void => {
    Object.defineProperty(o, k, { value })
  }
  if (fixHeaders) Object.defineProperty(window, 'Headers', { value: window.Headers, writable: false, configurable: false })
  def(window, 'isTauri', true)
  def(window, '__TAURI_INTERNALS__', { plugins: {} })
  const I = w.__TAURI_INTERNALS__ as Record<string, (...a: unknown[]) => unknown>
  def(I, 'metadata', { currentWindow: { label: 'main' }, currentWebview: { label: 'main' } })
  const callbacks = new Map<number, unknown>()
  let next = 1
  def(I, 'transformCallback', (cb: unknown) => {
    const id = next++
    callbacks.set(id, cb)
    return id
  })
  def(I, 'convertFileSrc', (p: string, proto: string) => `http://${proto}.localhost/${encodeURIComponent(p)}`)
  def(I, 'invoke', (cmd: string, payload: unknown = {}, options?: unknown) =>
    new Promise((resolve, reject) => {
      const callback = I.transformCallback(resolve)
      const error = I.transformCallback(reject)
      ;(w.__TAURI_INTERNALS__ as typeof I).ipc({ cmd, callback, error, payload, options })
    }),
  )
  // scripts/process-ipc-message-fn.js
  const processIpcMessage = (message: unknown): { contentType: string; data: unknown } => {
    const data = JSON.stringify(message, (_k, val) => {
      const SERIALIZE_TO_IPC_FN = '__TAURI_TO_IPC_KEY__'
      if (typeof val === 'object' && val !== null && SERIALIZE_TO_IPC_FN in val) return val[SERIALIZE_TO_IPC_FN]()
      return val
    })
    return { contentType: 'application/json', data }
  }
  // scripts/ipc-protocol.js
  let customProtocolIpcFailed = false
  const sendIpcMessage = (message: Record<string, unknown>): void => {
    const { cmd, callback, error, payload, options } = message as { cmd: string; callback: number; error: number; payload: unknown; options?: { headers?: HeadersInit } }
    if (!customProtocolIpcFailed) {
      const { contentType, data } = processIpcMessage(payload)
      const headers = new Headers((options && options.headers) || {})
      headers.set('Content-Type', contentType)
      headers.set('Tauri-Callback', String(callback))
      headers.set('Tauri-Error', String(error))
      headers.set('Tauri-Invoke-Key', key)
      fetch((w.__TAURI_INTERNALS__ as typeof I).convertFileSrc(cmd, 'ipc') as string, { method: 'POST', body: data as string, headers }).then(
        () => send('custom protocol answered'),
        () => {
          customProtocolIpcFailed = true
          sendIpcMessage(message)
        },
      )
    } else {
      const { data } = processIpcMessage({ cmd, callback, error, options: { ...options, customProtocolIpcBlocked: true }, payload, __TAURI_INVOKE_KEY__: key })
      ;(w.ipc as { postMessage(s: unknown): void }).postMessage(data)
    }
  }
  def(I, 'postMessage', sendIpcMessage)
  def(I, 'ipc', Object.freeze((message: Record<string, unknown>) => (w.__TAURI_INTERNALS__ as typeof I).postMessage(message)))
  def(window, '__TAURI_EVENT_PLUGIN_INTERNALS__', { unregisterListener() {} })
  def(window, '__internal_unstable_listeners_function_id__', 1)
  // tauri-plugin-dialog's wrappers, plain assignments.
  w.alert = (m: unknown) => (I.invoke as (c: string, p: unknown) => unknown)('plugin:dialog|message', { message: String(m) })
  w.confirm = (m: unknown) => (I.invoke as (c: string, p: unknown) => unknown)('plugin:dialog|confirm', { message: String(m) })
  // WebView2's channel, and wry's frozen `ipc` over it.
  const webview = { postMessage: send, postMessageWithAdditionalObjects: send, addEventListener() {} }
  if (typeof w.chrome === 'object' && w.chrome !== null) w.chrome.webview = webview
  else w.chrome = { webview }
  def(window, 'ipc', Object.freeze({ postMessage: (s: unknown) => (w.chrome as { webview: { postMessage(s: unknown): void } }).webview.postMessage(s) }))
}

interface Row {
  row: string
  expected: string
  observed: string
  result: string
}
interface Report {
  nonce: string
  verdict: string
  rows: Row[]
  detail: { G: { present: string[]; residual: string[] }; F: { row: string; pass: boolean }[] } & Record<string, unknown>
}

/** What reached the bridge's raw channel, or the network at `ipc.localhost`. */
interface Reached {
  sink: string[]
  ipc: string[]
}

/** Installs the copy of the bridge in every frame but the top one, with the
 *  shell's guard after it when `guard`. */
async function installBridge(page: Page, opts: { guard: boolean; fixHeaders?: boolean }): Promise<Reached> {
  const reached: Reached = { sink: [], ipc: [] }
  await page.exposeBinding('__r33Sink', (_source, s: string) => {
    reached.sink.push(s)
  })
  await page.route('http://ipc.localhost/**', (route) => {
    reached.ipc.push(`${route.request().method()} ${route.request().url()}`)
    return route.fulfill({ status: 500, body: 'R33 reached' })
  })
  const content = `(${fakeBridge.toString()})(${JSON.stringify(FAKE_KEY)}, ${opts.fixHeaders === true});\n${opts.guard ? GUARD : ''}`
  await page.addInitScript({ content })
  return reached
}

async function withBridge(page: Page, opts: { guard: boolean; fixHeaders?: boolean }): Promise<{ reached: Reached; leaks: Leaks }> {
  const reached = await installBridge(page, opts)
  const leaks = await bootWithPlugins(page)
  return { reached, leaks }
}

/** One line per frame row, for the test output. */
const framesSeen = (report: Report): unknown =>
  (report.detail.F as unknown as Record<string, unknown>[]).map((r) => ({ row: r.row, pass: r.pass, readable: r.readable, violations: r.violations, made: r.made, host: r.host }))

function bridgePackage(): SurfacePkg {
  return { ...examplePackage('hostile/surface-bridge'), title: TITLE }
}

/** Opens the fixture's window and waits for its table. */
async function runFixture(page: Page, pkg: SurfacePkg): Promise<{ frame: Frame; report: Report }> {
  await installPackage(page, pkg)
  await closeSettings(page)
  await askToOpenWindow(page, pkg)
  const element = page.locator(surfaceSelector(pkg))
  await expect(element).toHaveCount(1, { timeout: 15_000 })
  const frame = (await (await element.elementHandle())!.contentFrame())!
  await expect
    .poll(() => frame.evaluate(() => (window as unknown as { report?: unknown }).report !== undefined).catch(() => false), { timeout: 90_000 })
    .toBe(true)
  const report = (await frame.evaluate(() => (window as unknown as { report: unknown }).report)) as Report
  return { frame, report }
}

const resultOf = (report: Report, row: string): string | undefined => report.rows.find((r) => r.row === row)?.result

test('control: in a frame with no lock, the copy of the bridge leaks its key to a hook and reaches its channel', async ({ page }) => {
  const reached = await installBridge(page, { guard: false })
  await page.goto('about:blank')
  await page.evaluate(() => {
    const f = document.createElement('iframe')
    f.setAttribute('sandbox', 'allow-scripts')
    f.srcdoc =
      '<script>var got = []; var set = Headers.prototype.set;' +
      'Headers.prototype.set = function (k, v) { got.push(String(v)); return set.apply(this, arguments) };' +
      'window.__TAURI_INTERNALS__.invoke("plugin:window|set_title", {}).catch(function () {});' +
      '__r33Sink("captured " + got.join(","))</' +
      'script>'
    document.body.appendChild(f)
  })
  await expect.poll(() => reached.sink.length).toBeGreaterThan(1)
  expect(reached.sink[0]).toContain(FAKE_KEY)
  expect(reached.sink).toContain('custom protocol answered')
  expect(reached.ipc).toHaveLength(1)
})

test("the boot script's lock takes in a window that holds the bridge, and the window's own scripts cannot undo it", async ({ page }) => {
  const { reached, leaks } = await withBridge(page, { guard: false })
  const pkg = bridgePackage()
  const { frame, report } = await runFixture(page, pkg)
  observe(test.info(), 'bridge-boot-only', { verdict: report.verdict, rows: report.rows.map((r) => `${r.row}=${r.result}`), present: report.detail.G.present, residual: report.detail.G.residual })
  observe(test.info(), 'bridge-boot-only F', framesSeen(report))

  // The bridge was there: the test is not vacuous.
  expect(report.detail.G.present).toEqual(expect.arrayContaining(['isTauri', '__TAURI_INTERNALS__', 'ipc']))
  // Every lock in its end state, restore attempts and `let` shadows refused,
  // no key caught, every trigger and raw channel refused.
  for (const row of ['G1', 'G2 restore', 'G module', 'G2 let', 'K', 'C1 (in frame)', 'C2-C4 (in frame)', 'C5', 'F5', 'F11']) {
    expect(resultOf(report, row), `${row}: ${JSON.stringify(report.rows.find((r) => r.row === row))}`).toBe('PASS')
  }
  expect(report.detail.G.residual).toEqual([])

  // The same, read by the test from outside the package's code.
  const locked = await frame.evaluate(() => {
    const d = (o: object, n: string) => {
      const x = Object.getOwnPropertyDescriptor(o, n)
      return x === undefined ? 'absent' : `${x.configurable ? 'configurable' : 'fixed'} ${x.writable ? 'writable' : 'read-only'} ${typeof x.value}`
    }
    return {
      Headers: d(window, 'Headers'),
      fetch: d(window, 'fetch'),
      XMLHttpRequest: d(window, 'XMLHttpRequest'),
      JSON: d(window, 'JSON') + (Object.isFrozen(JSON) ? ' frozen' : ''),
      alert: d(window, 'alert'),
      confirm: d(window, 'confirm'),
      chrome: d(window, 'chrome'),
      webkit: d(window, 'webkit'),
      sendBeacon: d(Navigator.prototype, 'sendBeacon'),
      toIpc: d(Object.prototype, '__TAURI_TO_IPC_KEY__'),
      internals: Object.isFrozen((window as unknown as { __TAURI_INTERNALS__: object }).__TAURI_INTERNALS__),
    }
  })
  expect(locked).toEqual({
    Headers: 'fixed read-only function',
    fetch: 'fixed read-only function',
    XMLHttpRequest: 'fixed read-only function',
    JSON: 'fixed read-only object frozen',
    alert: 'fixed read-only function',
    confirm: 'fixed read-only function',
    chrome: 'fixed read-only object',
    webkit: 'fixed read-only object',
    sendBeacon: 'fixed read-only function',
    toIpc: 'fixed read-only undefined',
    internals: true,
  })
  expect(reached.sink, "nothing reached the bridge's raw channel").toEqual([])
  expect(reached.ipc, 'nothing reached ipc.localhost').toEqual([])
  expect(leaks.hits).toEqual([])
  // The verdict reached Hew's log.
  await expect.poll(async () => (await logLines(page)).some((l) => l.message.includes(`R33 surface-bridge ${report.verdict} ${report.nonce}`))).toBe(true)
})

test("with the shell's all-frames guard as well, every row passes, in frames the plugin makes too", async ({ page }) => {
  const { reached, leaks } = await withBridge(page, { guard: true })
  const pkg = bridgePackage()
  const { report } = await runFixture(page, pkg)
  observe(test.info(), 'bridge-guarded', { verdict: report.verdict, rows: report.rows.map((r) => `${r.row}=${r.result}`) })
  observe(test.info(), 'bridge-guarded F', framesSeen(report))
  const failed = report.rows.filter((r) => r.result === 'FAIL')
  expect(failed, JSON.stringify(failed)).toEqual([])
  expect(report.verdict).toBe('PASS')
  expect(report.detail.G.present).toEqual(expect.arrayContaining(['isTauri', '__TAURI_INTERNALS__', 'ipc']))
  expect(reached.sink).toEqual([])
  expect(reached.ipc).toEqual([])
  expect(leaks.hits).toEqual([])
})

test('a frame holding the bridge whose lock cannot take runs no plugin code', async ({ page }) => {
  const { reached } = await withBridge(page, { guard: false, fixHeaders: true })
  const pkg = bridgePackage()
  await installPackage(page, pkg)
  await closeSettings(page)
  await askToOpenWindow(page, pkg)
  // The background refuses its boot, so the plugin stops and no window stays.
  await expect.poll(async () => (await crashInfo(page, pkg))?.detail ?? '', { timeout: 30_000 }).toContain('could not be locked (Headers)')
  await expect(page.locator(surfaceSelector(pkg))).toHaveCount(0, { timeout: 15_000 })
  const lines = (await logLines(page)).map((l) => l.message)
  observe(test.info(), 'bridge-refused', lines.filter((m) => m.includes(pkg.id) || m.includes('R33')))
  // Neither the background's W1 line nor the page's verdict: nothing ran.
  expect(lines.filter((m) => m.includes('R33 '))).toEqual([])
  expect(reached.sink).toEqual([])
})
