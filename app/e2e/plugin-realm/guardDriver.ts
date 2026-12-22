/**
 * Runs guard rows in a plugin window as the host makes it (the real frame,
 * boot script and policy, through the probe page), on any of four engines:
 * Playwright's three, and the system's WebKitGTK over WebDriver (its
 * MiniBrowser, with link preconnect on, as an unguarded desktop webview has
 * it). Each row has a frame and a listener of its own, so many run at once.
 */
import { spawn, type ChildProcess } from 'node:child_process'
import type { TestInfo } from '@playwright/test'
import type { NetReport } from '../../src/plugins/probe/netRun'
import { heardContext } from './heardContext'
import { controlServer, forwarder, listen, type Control, type Forwarder, type Listener } from './listener'
import { controlPage, type GuardRow } from './guardRows'
import { routeSource } from './netRows'
import { documentCsp, scriptHash } from './probeCsp'

const PORT = Number(process.env.HEW_E2E_PORT ?? 4173)

/**
 * Runs in the window's frame before the boot script: keeps the engine's own
 * functions, for the rows that ask what a second line does once the first has
 * failed, and which functions the boot script replaced. A page never has it.
 */
export const PRELUDE = `(function () {
  var kept = Object.create(null), O = Object
  O.getOwnPropertyNames(globalThis).forEach(function (n) {
    // By name first: some globals throw when they are read here.
    if (!/^[A-Z]/.test(n)) return
    var c = globalThis[n]
    if (typeof c !== 'function') return
    var k = (kept[n] = Object.create(null))
    if (c.prototype) O.getOwnPropertyNames(c.prototype).forEach(function (m) { k[m] = O.getOwnPropertyDescriptor(c.prototype, m) })
    O.getOwnPropertyNames(c).forEach(function (m) { k['static ' + m] = O.getOwnPropertyDescriptor(c, m) })
  })
  globalThis.__hew_plain = function (owner, name, part) { var d = kept[owner] && kept[owner][name]; return d && d[part || 'value'] }
})()`

/** One page that runs scripts for the driver. */
interface Browser {
  version: string
  goto(url: string): Promise<void>
  /** The value of a JavaScript expression, as JSON; promises are not waited for. */
  read<T>(expression: string): Promise<T>
  close(): Promise<void>
}

async function playwrightBrowser(info: TestInfo): Promise<Browser> {
  const context = await heardContext(info)
  const page = await context.newPage()
  return {
    version: context.browser()?.version() ?? (await page.evaluate(() => navigator.userAgent)),
    goto: async (url) => void (await page.goto(url)),
    read: (expression) => page.evaluate(expression),
    close: () => context.close(),
  }
}

const DRIVER = process.env.HEW_WEBKITGTK_DRIVER ?? '/usr/bin/WebKitWebDriver'
const BROWSER = process.env.HEW_WEBKITGTK_BROWSER ?? '/usr/libexec/webkit2gtk-4.1/MiniBrowser'

async function webkitgtkBrowser(): Promise<Browser> {
  const port = PORT + 1000
  const driver: ChildProcess = spawn(DRIVER, [`--port=${port}`], { stdio: 'ignore' })
  const ask = async (method: string, path: string, body?: unknown): Promise<unknown> => {
    const r = await fetch(`http://127.0.0.1:${port}${path}`, {
      method,
      headers: body === undefined ? {} : { 'content-type': 'application/json' },
      body: body === undefined ? undefined : JSON.stringify(body),
    })
    const j = (await r.json()) as { value: unknown }
    if (!r.ok) throw new Error(JSON.stringify(j))
    return j.value
  }
  for (let i = 0; ; i++) {
    try {
      await ask('GET', '/status')
      break
    } catch (e) {
      if (i > 40) throw e
      await new Promise((r) => setTimeout(r, 250))
    }
  }
  const session = (await ask('POST', '/session', {
    capabilities: { alwaysMatch: { 'webkitgtk:browserOptions': { binary: BROWSER, args: ['--automation'] } } },
  })) as { sessionId: string; capabilities: { browserName: string; browserVersion: string } }
  const at = `/session/${session.sessionId}`
  return {
    version: `${session.capabilities.browserName} ${session.capabilities.browserVersion}`,
    goto: async (url) => void (await ask('POST', `${at}/url`, { url })),
    read: async <T>(expression: string) => JSON.parse(((await ask('POST', `${at}/execute/sync`, { script: `return JSON.stringify((${expression})) ?? 'null'`, args: [] })) as string) ?? 'null') as T,
    async close() {
      await ask('DELETE', at).catch(() => {})
      driver.kill()
    },
  }
}

export interface GuardResult<T = unknown> {
  cell: string
  /** What the route answered in the window, and on a frame with no guard. */
  guarded: T
  control: T
  /** The window ran the route at all. */
  ran: boolean
  heard: string[]
  controlHeard: string[]
}

export interface GuardDriver {
  version: string
  run<T>(rows: readonly GuardRow[], opts?: { control?: boolean }): Promise<GuardResult<T>[]>
  close(): Promise<void>
}

const AT_ONCE = 13
const pause = (ms: number): Promise<void> => new Promise((r) => setTimeout(r, ms))

export async function guardDriver(info: TestInfo): Promise<GuardDriver> {
  const browser = info.project.name === 'webkitgtk' ? await webkitgtkBrowser() : await playwrightBrowser(info)
  const hew: Forwarder = await forwarder(PORT, documentCsp(PRELUDE))
  const control: Control = await controlServer()

  const until = async <T>(expression: string, ms: number, what: string): Promise<T> => {
    for (const end = Date.now() + ms; ; ) {
      const got = await browser.read<T | null>(expression)
      if (got !== null && got !== undefined) return got
      if (Date.now() > end) throw new Error(`${what}: nothing after ${ms} ms`)
      await pause(250)
    }
  }

  async function runControls(rows: readonly GuardRow[], ears: Listener[]): Promise<unknown[]> {
    control.set(controlPage(rows, ears.map((e) => e.url)))
    await browser.goto(`${control.origin}/control`)
    const all = await until<Record<number, { detail: unknown }>>(`window.__rows && Object.keys(window.__rows).length === ${rows.length} ? window.__rows : null`, 30_000, 'the unguarded rows')
    await pause(1500)
    return rows.map((_, i) => all[i].detail)
  }

  async function openProbe(): Promise<void> {
    await browser.goto(`${control.origin}/blank`)
    await browser.goto(`${hew.origin}/`)
    await browser.read(`void localStorage.setItem('hew.settings.preview', JSON.stringify({ off: [], on: ['plugins'] }))`)
    // Another page first: a change of the fragment alone loads nothing.
    await browser.goto(`${control.origin}/blank`)
    await browser.goto(`${hew.origin}/#plugin-probe?rows=none`)
    await until('window.__hew_probe && window.__hew_probe.done === true ? true : null', 60_000, 'the probe page')
    // The prelude goes into each window's frame, ahead of the boot script, and
    // its hash into the frame's policy; the rest of the frame is as shipped.
    await browser.read(`void (() => {
  const d = Object.getOwnPropertyDescriptor(HTMLIFrameElement.prototype, 'srcdoc')
  Object.defineProperty(HTMLIFrameElement.prototype, 'srcdoc', {
    configurable: true,
    get: d.get,
    set(v) {
      d.set.call(this, v.replace('script-src blob:', ${JSON.stringify(`script-src blob: ${scriptHash(PRELUDE)}`)}).replace('<script>', () => ${JSON.stringify(`<script>${PRELUDE}</script><script>`).replace(/</g, '\\u003c')}))
    },
  })
})()`)
  }

  return {
    version: browser.version,
    async run<T>(rows: readonly GuardRow[], opts: { control?: boolean } = {}) {
      const ears = await Promise.all(rows.map(() => listen()))
      const plain = await Promise.all(rows.map(() => listen()))
      try {
        const controls: unknown[] = []
        if (opts.control !== false)
          for (let i = 0; i < rows.length; i += AT_ONCE) controls.push(...(await runControls(rows.slice(i, i + AT_ONCE), plain.slice(i, i + AT_ONCE))))
        await openProbe()
        const reports: NetReport[] = []
        for (let i = 0; i < rows.length; i += AT_ONCE) {
          const arms = rows.slice(i, i + AT_ONCE).map((row, j) => ({ kind: 'window', code: routeSource(row.file), url: ears[i + j].url, rel: row.cell }))
          await browser.read(`void (() => {
  window.__guard_rows = null
  Promise.all(${JSON.stringify(arms)}.map((arm) => window.__hew_net_run(arm))).then((r) => { window.__guard_rows = r }, (e) => { window.__guard_rows = { error: String(e) } })
})()`)
          const got = await until<NetReport[] | { error: string }>('window.__guard_rows', 60_000, 'the window rows')
          if (!Array.isArray(got)) throw new Error(got.error)
          reports.push(...got)
        }
        return rows.map((row, i) => ({
          cell: row.cell,
          guarded: reports[i].detail as T,
          control: (controls[i] ?? null) as T,
          ran: reports[i].ran,
          heard: [...ears[i].seen],
          controlHeard: [...plain[i].seen],
        }))
      } finally {
        await Promise.all([...ears, ...plain].map((l) => l.close()))
      }
    },
    async close() {
      await browser.close()
      await hew.close()
      await control.close()
    },
  }
}
