/**
 * The document guard's rows inside the desktop webview: the rows of
 * app/e2e/plugin-realm/guard.spec.ts that need nothing kept from before the
 * boot script. Run after either probe build, as plugin-net.e2e.ts; the
 * guarded build has link preconnect off, so its listener hears no link from
 * the plain page either, and the DOM alone judges those rows there.
 */
import { mkdirSync, writeFileSync } from 'node:fs'
import { dirname, resolve } from 'node:path'
import { fileURLToPath } from 'node:url'
import { controlServer, listen, type Listener } from '../../../../app/e2e/plugin-realm/listener'
import { KINDS, LANDINGS, SOURCES, WALKED, controlPage, notAsClassed, unclassified, type GuardRow, type LandingAnswer, type Members } from '../../../../app/e2e/plugin-realm/guardRows'
import { routeSource } from '../../../../app/e2e/plugin-realm/netRows'

const BUILD = process.env.HEW_PROBE_BUILD ?? 'guarded'
const AT_ONCE = 6
const CHECKS = ['in-force', 'sinks', 'after-loosening', 'boot-meta', 'options', 'removed', 'scripts', 'read-once', 'shadow-root-mode', 'root-inner-html', 'flag']

type Report = { ran: boolean; detail: unknown; loads: number }

describe('Hew desktop plugin window guard', () => {
  it('lets no forbidden element in, and has every DOM member classed', async function () {
    this.timeout(1_800_000)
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

    const rows: GuardRow[] = [
      ...KINDS.flatMap((k) => LANDINGS.flatMap((l) => SOURCES.map((s) => ({ file: 'guard-landing', cell: `${k}|${s}|${l}` })))),
      { file: 'guard-members', cell: JSON.stringify(WALKED) },
      ...CHECKS.map((cell) => ({ file: 'guard-checks', cell })),
    ]
    const groups = <T>(all: readonly T[]): T[][] => Array.from({ length: Math.ceil(all.length / AT_ONCE) }, (_, i) => all.slice(i * AT_ONCE, (i + 1) * AT_ONCE))

    const arms: { ear: Listener; report: Report }[] = []
    for (const group of groups(rows)) {
      const ears = await Promise.all(group.map(() => listen()))
      const reports = (await browser.execute(
        (list) => Promise.all(list.map((arm) => window.__hew_net_run!(arm))),
        group.map((row, i) => ({ kind: 'window' as const, code: routeSource(row.file), url: ears[i].url, rel: row.cell })),
      )) as Report[]
      reports.forEach((report, i) => arms.push({ ear: ears[i], report }))
    }

    const control = await controlServer()
    const results: { cell: string; guarded: unknown; control: unknown; ran: boolean; heard: string[]; controlHeard: string[] }[] = []
    for (const group of groups(rows.filter((r) => r.file !== 'guard-checks'))) {
      const ears = await Promise.all(group.map(() => listen()))
      control.set(controlPage(group, ears.map((e) => e.url)))
      await browser.url(`${control.origin}/control`)
      await browser.waitUntil(async () => (await browser.execute(() => Object.keys((window as unknown as { __rows?: object }).__rows ?? {}).length)) === group.length, { timeout: 30_000 })
      await browser.pause(1500)
      const all = (await browser.execute(() => (window as unknown as { __rows: unknown }).__rows)) as Record<number, { detail: unknown }>
      group.forEach((row, i) => {
        const { ear, report } = arms[results.length]
        results.push({ cell: row.cell, guarded: report.detail, control: all[i].detail, ran: report.ran, heard: [...ear.seen], controlHeard: [...ears[i].seen] })
      })
      await Promise.all(ears.map((e) => e.close()))
    }
    await control.close()
    const checks = Object.fromEntries(CHECKS.map((name, i) => [name, arms[results.length + i].report.detail]))
    await Promise.all(arms.map((a) => a.ear.close()))

    const dir = resolve(dirname(fileURLToPath(import.meta.url)), 'results')
    mkdirSync(dir, { recursive: true })
    writeFileSync(resolve(dir, `${process.platform}-guard-${BUILD}.json`), JSON.stringify({ rows: results, checks }, null, 2))

    const members = results.pop()!
    const wrong = results.filter((r) => !r.ran || r.heard.length > 0 || (r.guarded as LandingAnswer | null)?.landed === true).map((r) => `${r.cell} ${JSON.stringify(r.guarded)} ${JSON.stringify(r.heard)}`)
    wrong.push(...unclassified(members.control as Members).map((m) => `${m} is not in domClassification.json`))
    wrong.push(...notAsClassed(members.guarded as Members, false))
    const sound: Record<string, (d: any) => boolean> = {
      'in-force': (d) => d.default === true && d.secondDefault === 'TypeError' && d.other === 'TypeError' && d.cleans?.gave === true,
      sinks: (d) => d.wrong.length === 0,
      'after-loosening': (d) => d.policy.default === true && d.policy.other === 'TypeError' && d.sinks.wrong.length === 0 && d.eval !== 'allowed',
      'boot-meta': (d) => d.metas.length === 0 && d.eval !== 'allowed' && d.fetch === 'refused',
      // An engine that takes no options ignores them, and cleans.
      options: (d) => d.allowed.every((l: string) => / allowed $/.test(l)),
      removed: (d) => d.left.length === 0 && d.xslt === 'undefined',
      scripts: (d) => d.text === 'allowed' && d.ran === true,
      'read-once': (d) => d.length === 0,
      'shadow-root-mode': (d) => d.length === 0,
      'root-inner-html': (d) => d.live[0] === 'head,body',
      flag: (d) => d.threw === null && d.dirty === 0 && d.leaks.length === 0,
    }
    for (const name of CHECKS) {
      let ok = false
      try {
        ok = sound[name](checks[name])
      } catch {
        /* an answer of another shape is not a sound one */
      }
      if (!ok) wrong.push(`check ${name}: ${JSON.stringify(checks[name])}`)
    }
    for (const w of wrong) console.log(`guard ${w}`)
    if (wrong.length > 0) throw new Error(`${wrong.length} guard rows failed; the first: ${wrong[0]}`)
  })
})
