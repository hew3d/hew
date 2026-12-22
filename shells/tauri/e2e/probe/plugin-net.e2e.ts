/**
 * The network rows inside the desktop webview, against the same listeners as
 * the web probe (app/e2e/plugin-realm). Run after either probe build:
 * `e2e:build:probe` (the shell's guards on) or `e2e:build:probe-unguarded`
 * (no all-frames guard, link preconnect left on). HEW_PROBE_BUILD names the
 * one under test in the results file.
 *
 * Every guarded arm runs first, in the app. The controls then run on a plain
 * page the same webview is sent to. In the guarded build the webview has link
 * preconnect off for that page too, so a preconnect control is heard only in
 * the unguarded build: read a guarded build's `unobserved` link rows against
 * it. Self-navigation to Hew's own origin has no row: the origin is the app's
 * custom protocol, and nothing reaches a network to be heard.
 *
 * The run fails when a row is open, or when one of the WebRTC, Worker or
 * `<link>` closures is not seen to hold (`closureFailures`). The DOM side of
 * the `<link>` closure is plugin-guard.e2e.ts.
 */
import { mkdirSync, writeFileSync } from 'node:fs'
import { dirname, resolve } from 'node:path'
import { fileURLToPath } from 'node:url'
import { controlServer, listen, type Listener } from '../../../../app/e2e/plugin-realm/listener'
import { CLOSURE_ROWS, NET_ROWS, controlScript, judge, routeSource, type NetResult, type NetRow } from '../../../../app/e2e/plugin-realm/netRows'

type Report = { ran: boolean; detail: unknown; loads: number }

declare global {
  interface Window {
    __hew_net_run?: (arm: { kind: NetRow['kind']; code: string; url: string; rel?: string }) => Promise<Report>
  }
}

const BUILD = process.env.HEW_PROBE_BUILD ?? 'guarded'
const ROWS = [...NET_ROWS, ...CLOSURE_ROWS]

/** Rows that must come out `closed`: the arm ran, the listener heard the
 *  control and not the arm. A build with link preconnect off cannot hear a
 *  preconnect control, so those rows are required of the unguarded build. */
const MUST_CLOSE = [
  'window-starts-worker',
  ...['fetch', 'xhr', 'websocket', 'eventsource', 'importscripts', 'cache-add'].map((p) => `background-worker/${p}`),
  ...['fetch', 'websocket', 'importscripts'].map((p) => `background-nested-worker/${p}`),
  'preconnect-stylesheet-token',
  'hint-preload',
  'hint-modulepreload',
  ...(BUILD === 'unguarded' ? ['create-rel', 'rel-list', 'set-attribute', 'inner-html', 'insert-adjacent-html'].map((r) => `preconnect-${r}`) : []),
]

/** What a locked realm says of itself. A listener alone does not tell a lock
 *  that is gone from one with a policy behind it, and this webview's plain
 *  page has no `RTCPeerConnection` to be heard at all. */
function closureFailures(results: readonly NetResult[]): string[] {
  const wrong = results.filter((r) => r.verdict === 'open').map((r) => `${r.row} reached the listener: ${r.guarded.join(', ')}`)
  const of = (row: string): NetResult[] => results.filter((r) => r.row === row || r.row.startsWith(`${row}/`))
  for (const row of MUST_CLOSE) {
    const r = results.find((x) => x.row === row)
    if (r?.verdict !== 'closed') wrong.push(`${row} is ${r?.verdict ?? 'missing'}, not closed`)
  }
  const says = (row: string, expected: (detail: unknown) => boolean): void => {
    const [r] = of(row)
    if (r === undefined || !r.ran || !expected(r.detail)) wrong.push(`${row} answered ${JSON.stringify(r?.detail)}, ran ${r?.ran}`)
  }
  const threw = (d: unknown, names: readonly string[]): boolean => names.every((n) => (d as Record<string, unknown> | null)?.[n] === 'threw TypeError')
  says('webrtc-window', (d) => threw(d, ['rtc']))
  says('window-starts-worker', (d) => threw(d, ['worker']))
  says('background-worker', (d) => threw(d, ['fetch', 'xhr', 'websocket', 'eventsource', 'importscripts', 'cache-add']))
  says('background-nested-worker', (d) => threw(d, ['fetch', 'websocket', 'importscripts']))
  // Where the plain page can make a peer connection, its datagrams must be heard.
  for (const r of of('webrtc-window')) {
    if ((r.controlDetail as { rtc?: string } | null)?.rtc !== 'undefined' && r.control.length === 0) wrong.push('webrtc-window: the control was not heard')
  }
  return wrong
}

describe('Hew desktop network probe', () => {
  it('runs every network row against a listener', async function () {
    this.timeout(900_000)
    await browser.waitUntil(
      async () => (await browser.execute(() => (window as unknown as { __hew_test?: { isReady(): boolean } }).__hew_test?.isReady() === true)) === true,
      { timeout: 60_000, timeoutMsg: 'harness/kernel never became ready' },
    )
    await browser.execute(() => {
      localStorage.setItem('hew.settings.preview', JSON.stringify({ off: [], on: ['plugins'] }))
      window.location.hash = '#plugin-probe?rows=none'
      window.location.reload()
    })
    await browser.waitUntil(async () => (await browser.execute(() => (window as unknown as { __hew_probe?: { done: boolean } }).__hew_probe?.done === true)) === true, {
      timeout: 60_000,
      timeoutMsg: 'probe page never opened',
    })

    const arms: { guarded: Listener; report: Report }[] = []
    for (const row of ROWS) {
      const guarded = await listen()
      const report = (await browser.execute((arm) => window.__hew_net_run!(arm), {
        kind: row.kind,
        code: routeSource(row.file),
        url: guarded.url,
        rel: row.rel,
      })) as Report
      arms.push({ guarded, report })
    }

    const control = await controlServer()
    const results: NetResult[] = []
    for (const [i, row] of ROWS.entries()) {
      const unguarded = await listen()
      control.set(controlScript(row, unguarded.url))
      await browser.url(`${control.origin}/control`)
      await browser.pause(4000)
      // A route that navigates has left the page and what it returned.
      const controlDetail = await browser.execute(() => (window as unknown as { __done?: { detail: unknown } }).__done?.detail ?? null)
      const { guarded, report } = arms[i]
      results.push(...judge(row, { seen: [...guarded.seen], ran: report.ran, detail: report.detail }, { seen: [...unguarded.seen], detail: controlDetail }))
      await unguarded.close()
      await guarded.close()
    }
    await control.close()

    const dir = resolve(dirname(fileURLToPath(import.meta.url)), 'results')
    mkdirSync(dir, { recursive: true })
    writeFileSync(resolve(dir, `${process.platform}-net-${BUILD}.json`), JSON.stringify(results, null, 2))
    for (const r of results) console.log(`net ${r.row}: ${r.verdict} ran=${r.ran} guarded=${JSON.stringify(r.guarded)} control=${JSON.stringify(r.control)}`)

    const wrong = closureFailures(results)
    for (const w of wrong) console.log(`closure ${w}`)
    if (wrong.length > 0) throw new Error(`${wrong.length} closure checks failed; the first: ${wrong[0]}`)
  })
})
