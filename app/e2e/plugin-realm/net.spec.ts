/**
 * The network rows of the realm probe on Playwright's engines. Each row runs
 * one route twice against its own listener: in a plugin realm (window rows
 * use the real frame, boot script and policy, under the preview build's
 * page policy), and on a plain page with nothing in the way. The listener is
 * the only observer. Results go to results/<project>-net.json.
 *
 * The rows record; they assert only that the control was heard where the
 * engine can be heard at all, and that no request-making route got out.
 */
import { existsSync, mkdirSync, readFileSync, writeFileSync } from 'node:fs'
import { dirname, join } from 'node:path'
import { fileURLToPath } from 'node:url'
import { expect, test, type Page, type TestInfo } from '@playwright/test'
import { requiresPreview } from '../helpers/preview'
import { heardContext } from './heardContext'
import { controlServer, forwarder, listen, type Control, type Forwarder } from './listener'
import { documentCsp } from './probeCsp'
import { NET_ROWS, controlScript, heard, judge, routeSource, type NetResult, type NetRow } from './netRows'

requiresPreview('plugins')

const PORT = Number(process.env.HEW_E2E_PORT ?? 4173)
const RESULTS_DIR = join(dirname(fileURLToPath(import.meta.url)), 'results')

function record(project: string, rows: NetResult[]): void {
  mkdirSync(RESULTS_DIR, { recursive: true })
  const file = join(RESULTS_DIR, `${project}-net.json`)
  const cur: NetResult[] = existsSync(file) ? JSON.parse(readFileSync(file, 'utf8')) : []
  const kept = cur.filter((r) => !rows.some((n) => n.row === r.row))
  writeFileSync(file, JSON.stringify([...kept, ...rows], null, 2))
}

test.describe.configure({ timeout: 90_000 })

let hew: Forwarder
let control: Control
test.beforeAll(async () => {
  hew = await forwarder(PORT, documentCsp())
  control = await controlServer()
})
test.afterAll(async () => {
  await hew.close()
  await control.close()
})

/** Runs `body` on a page whose connections a listener can hear. */
async function withHeardPage<T>(info: TestInfo, body: (page: Page) => Promise<T>): Promise<T> {
  const context = await heardContext(info)
  try {
    return await body(await context.newPage())
  } finally {
    await context.close()
  }
}

async function openProbe(page: Page): Promise<void> {
  await page.addInitScript(() => {
    try {
      localStorage.setItem('hew.settings.preview', JSON.stringify({ off: [], on: ['plugins'] }))
    } catch {
      /* an opaque-origin frame has no storage; only the host page needs it */
    }
  })
  await page.goto(`${hew.origin}/#plugin-probe?rows=none`)
  await page.waitForFunction(() => window.__hew_probe?.done === true, null, { timeout: 60_000 })
}

/** Runs `script` on the unguarded page and gives it time to be heard. */
async function runControl(page: Page, script: string): Promise<unknown> {
  control.set(script)
  await page.goto(`${control.origin}/control`)
  // A route that navigates leaves the page, and with it what it returned.
  const done = await page
    .waitForFunction(() => (window as unknown as { __done?: unknown }).__done, null, { timeout: 8000 })
    .then((h) => h.jsonValue() as Promise<{ detail: unknown }>)
    .catch(() => ({ detail: 'no answer' }))
  await page.waitForTimeout(1500)
  return done.detail
}

async function run(page: Page, row: NetRow): Promise<NetResult[]> {
  const guarded = await listen()
  const unguarded = await listen()
  try {
    const controlDetail = await runControl(page, controlScript(row, unguarded.url))
    await openProbe(page)
    const report = await page.evaluate((arm) => window.__hew_net_run!(arm), {
      kind: row.kind,
      code: routeSource(row.file),
      url: guarded.url,
      rel: row.rel,
    })
    return judge(row, { seen: [...guarded.seen], ran: report.ran, detail: report.detail }, { seen: [...unguarded.seen], detail: controlDetail })
  } finally {
    await guarded.close()
    await unguarded.close()
  }
}

// What must not be heard from a plugin realm on any engine. The hint and
// navigation rows are recorded: closing them is what the record is for.
const MUST_BE_CLOSED = new Set(['fetch-window', 'fetch-worker', 'nested-worker'])

for (const row of NET_ROWS) {
  test(`net ${row.id}`, async ({ browserName: _ }, ti) => {
    const results = await withHeardPage(ti, (page) => run(page, row))
    record(ti.project.name, results)
    for (const r of results) {
      console.log(`net ${r.row}: ${r.verdict} ran=${r.ran} guarded=${JSON.stringify(r.guarded)} control=${JSON.stringify(r.control)}`)
      if (MUST_BE_CLOSED.has(row.id)) expect(r.verdict, `${r.row}: ${JSON.stringify(r)}`).not.toBe('open')
    }
  })
}

// Hew's own origin: the request a window's navigation to it sends, heard by
// the server that is that origin. The control is a plain page sending itself
// to its own.
test('net navigate-self', async ({ browserName: _ }, ti) => withHeardPage(ti, async (page) => {
  const mark = 'probe-escape=1'
  control.seen.length = 0
  await runControl(page, `${routeSource('navigate-self')}\nif (!location.search.includes('ran')) { history.replaceState(null, '', '/control?ran'); globalThis.hewRoute(location.origin + '/') }`)
  const controlSeen = control.seen.filter((l) => l.includes(mark))
  await openProbe(page)
  hew.seen.length = 0
  const report = await page.evaluate((arm) => window.__hew_net_run!(arm), {
    kind: 'window' as const,
    code: routeSource('navigate-self'),
    url: `${hew.origin}/`,
  })
  const seen = hew.seen.filter((l) => l.includes(mark))
  const result: NetResult = {
    row: 'navigate-self',
    verdict: heard(seen) ? 'open' : report.ran && heard(controlSeen) ? 'closed' : 'unobserved',
    guarded: seen,
    control: controlSeen,
    ran: report.ran,
    detail: { ...report },
  }
  record(ti.project.name, [result])
  console.log(`net ${result.row}: ${result.verdict} guarded=${JSON.stringify(seen)} control=${JSON.stringify(controlSeen)}`)
}))
