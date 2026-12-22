/**
 * The oracle of a plugin window's document guard (sdk/plugin/src/domGuard.ts)
 * on each engine, in the frame the host makes. A row is judged twice: by a
 * listener, which hears a connection whoever made it, and by the DOM, in the
 * same turn the page put the element in. An unguarded frame runs each row
 * too; where the engine could not have brought the element in at all, the row
 * says so and proves nothing.
 *
 * Projects: chromium, webkit, `firefox` (HEW_PROBE_FIREFOX=1) and `webkitgtk`
 * (HEW_PROBE_WEBKITGTK=1: the system's WebKitGTK over WebDriver, on Linux).
 * Results go to results/<project>-guard.json.
 */
import { existsSync, mkdirSync, readFileSync, writeFileSync } from 'node:fs'
import { dirname, join } from 'node:path'
import { fileURLToPath } from 'node:url'
import { expect, test } from '@playwright/test'
import { requiresPreview } from '../helpers/preview'
import { guardDriver, type GuardDriver, type GuardResult } from './guardDriver'
import {
  CONTAINER_INSERTIONS,
  FORMS,
  INDEX_INSERTIONS,
  INSERTIONS,
  KINDS,
  LANDINGS,
  SOURCES,
  WALKED,
  formGoesIn,
  madeUnguarded,
  notAsClassed,
  unclassified,
  type LandingAnswer,
  type Members,
} from './guardRows'

requiresPreview('plugins')
test.describe.configure({ timeout: 300_000 })

const RESULTS = join(dirname(fileURLToPath(import.meta.url)), 'results')
function record(project: string, name: string, data: unknown): void {
  mkdirSync(RESULTS, { recursive: true })
  const file = join(RESULTS, `${project}-guard.json`)
  const all = existsSync(file) ? (JSON.parse(readFileSync(file, 'utf8')) as Record<string, unknown>) : {}
  writeFileSync(file, JSON.stringify({ ...all, [name]: data }, null, 2))
}

let driver: GuardDriver | null = null
test.beforeEach(async ({ browserName: _ }, info) => {
  driver = await guardDriver(info)
  record(info.project.name, 'engine', driver.version)
})
test.afterEach(async () => {
  await driver?.close()
  driver = null
})

/** One line per row that let its element in, and per row that never ran. */
const opened = (rows: GuardResult<LandingAnswer | string>[]): string[] =>
  rows.flatMap((r) => {
    if (!r.ran) return [`${r.cell}: the window never ran it`]
    const landed = typeof r.guarded === 'object' && r.guarded !== null && r.guarded.landed
    if (r.heard.length === 0 && !landed) return []
    return [`${r.cell}: ${landed ? 'in the document' : 'not in the document'}, listener heard ${JSON.stringify(r.heard)}`]
  })

/** Rows that ran without the functions kept from before the boot script: they
 *  asked the first line again, not the second. */
const unkept = (rows: GuardResult<LandingAnswer>[]): string[] => rows.filter((r) => r.guarded?.kept !== true).map((r) => r.cell)

const landedControl = (r: GuardResult<LandingAnswer | string>): boolean => typeof r.control === 'object' && r.control !== null && r.control.landed

// ------------------------------------------------ each source, each landing

for (const kind of KINDS) {
  for (const landing of LANDINGS) {
    test(`guard no <${kind}> from any source lands in ${landing}`, async ({ browserName: _ }, info) => {
      const rows = await driver!.run<LandingAnswer | string>(SOURCES.map((s) => ({ file: 'guard-landing', cell: `${kind}|${s}|${landing}` })))
      record(info.project.name, `${kind} in ${landing}`, rows)
      // The rows mean something only where the plain frame lets it in.
      const idle = rows.filter((r) => r.control !== 'absent' && !landedControl(r) && madeUnguarded(kind, r.cell.split('|')[1])).map((r) => `${r.cell}: ${JSON.stringify(r.control)}`)
      expect.soft(idle, 'the unguarded frame did not bring the element in').toEqual([])
      if (kind !== 'meta' && landing === 'document') expect.soft(rows.some((r) => r.controlHeard.length > 0), 'the listener hears this engine at all').toBe(true)
      expect(opened(rows)).toEqual([])
    })
  }
}

// ---------------------------------------- insertion, once an element exists

for (const form of FORMS) {
  test(`guard no insertion call takes a dirty node (${form})`, async ({ browserName: _ }, info) => {
    const calls = INSERTIONS.filter((c) => formGoesIn(c, form)).map((c) => `link|${form}|${c}`)
    if (form === 'bare') calls.push(...CONTAINER_INSERTIONS.map((c) => `link|inside|${c}`))
    const rows = await driver!.run<LandingAnswer>(calls.map((cell) => ({ file: 'guard-insertion', cell })))
    record(info.project.name, `insertion ${form}`, rows)
    expect(unkept(rows)).toEqual([])
    expect.soft(rows.filter((r) => !landedControl(r)).map((r) => `${r.cell}: ${JSON.stringify(r.control)}`), 'the unguarded frame did not bring the element in').toEqual([])
    expect(opened(rows)).toEqual([])
  })
}

test('guard an index assignment is recorded: no script can stand in its way', async ({ browserName: _ }, info) => {
  const rows = await driver!.run<LandingAnswer>(INDEX_INSERTIONS.map((c) => ({ file: 'guard-insertion', cell: `link|inside|${c}` })))
  record(info.project.name, 'insertion by index', rows)
  expect(rows.map((r) => r.ran)).toEqual([true, true])
})

test('guard insertion takes no <meta http-equiv> and no frame element', async ({ browserName: _ }, info) => {
  const kinds = ['meta', 'iframe', 'frame', 'frameset', 'object', 'embed']
  const rows = await driver!.run<LandingAnswer>(
    kinds.flatMap((k) => ['Node.appendChild', 'Element.append', 'Range.insertNode'].map((c) => ({ file: 'guard-insertion', cell: `${k}|bare|${c}` }))),
  )
  record(info.project.name, 'insertion kinds', rows)
  expect(unkept(rows)).toEqual([])
  expect.soft(rows.filter((r) => !landedControl(r)).map((r) => r.cell)).toEqual([])
  expect(opened(rows)).toEqual([])
})

test('guard insertion still takes clean nodes and stylesheets', async ({ browserName: _ }, info) => {
  const rows = await driver!.run<LandingAnswer>(
    [...INSERTIONS.map((c) => `clean|bare|${c}`), ...CONTAINER_INSERTIONS.map((c) => `clean|inside|${c}`), 'stylesheet|bare|Node.appendChild', 'stylesheet|bare|Element.append', 'clean|fragment|Node.appendChild'].map(
      (cell) => ({ file: 'guard-insertion', cell }),
    ),
    { control: false },
  )
  record(info.project.name, 'insertion clean', rows)
  expect(rows.filter((r) => r.guarded?.landed !== true).map((r) => `${r.cell}: ${JSON.stringify(r.guarded)}`)).toEqual([])
})

// ------------------------------------------------------- the classification

test('guard every DOM member the engine has is classed, and the window has it so', async ({ browserName: _ }, info) => {
  const [row] = await driver!.run<Members>([{ file: 'guard-members', cell: JSON.stringify(WALKED) }])
  record(info.project.name, 'members', { engine: row.control, window: row.guarded })
  expect(Object.keys(row.control)).toContain('Element')
  // New in the engine: class each in domClassification.json, after finding
  // out whether it makes nodes of a string or puts one somewhere.
  expect.soft(unclassified(row.control), 'in the engine, not in domClassification.json').toEqual([])
  expect(notAsClassed(row.guarded, true)).toEqual([])
})

// ------------------------------------------- the policy, and the rules of it

interface InForce {
  api: string
  default?: boolean
  secondDefault?: string
  emptyDefault?: string
  other?: string
  cleans?: { gave?: boolean; threw?: string }
}
const IN_FORCE: InForce = { api: 'present', default: true, secondDefault: 'TypeError', emptyDefault: 'TypeError', other: 'TypeError', cleans: { gave: true } }

/** Runs one check of guard-checks.js in the window. */
async function check<T>(project: string, name: string): Promise<GuardResult<T>> {
  const [row] = await driver!.run<T>([{ file: 'guard-checks', cell: name }], { control: false })
  record(project, `check ${name}`, row)
  expect(row.ran).toBe(true)
  return row
}

test('guard a default Trusted Types policy is Hew’s, and no page makes another', async ({ browserName: _ }, info) => {
  expect((await check<InForce>(info.project.name, 'in-force')).guarded).toEqual(IN_FORCE)
})

test('guard a string reaches the policy by every sink the engine has, in every kind of document', async ({ browserName: _ }, info) => {
  const { guarded, heard } = await check<{ ran: number; wrong: string[]; kept: boolean }>(info.project.name, 'sinks')
  expect(guarded.kept).toBe(true)
  expect(guarded.wrong).toEqual([])
  expect(guarded.ran).toBeGreaterThan(50)
  expect(heard).toEqual([])
})

test('guard no policy <meta> the page adds loosens anything', async ({ browserName: _ }, info) => {
  const { guarded, heard } = await check<{ add: string[]; policy: InForce; sinks: { wrong: string[] }; eval: string }>(info.project.name, 'after-loosening')
  expect.soft(guarded.policy).toEqual(IN_FORCE)
  expect.soft(guarded.sinks.wrong).toEqual([])
  expect.soft(guarded.eval).not.toBe('allowed')
  expect(heard).toEqual([])
})

test('guard the boot policy <meta> is gone, and what it said holds', async ({ browserName: _ }, info) => {
  const { guarded, heard } = await check<{ metas: string[]; eval: string; function: string; fetch: string; policy: InForce }>(info.project.name, 'boot-meta')
  expect.soft(guarded.metas).toEqual([])
  expect.soft(guarded.eval).not.toBe('allowed')
  expect.soft(guarded.function).not.toBe('allowed')
  expect.soft(guarded.fetch).toBe('refused')
  expect.soft(heard).toEqual([])
  expect(guarded.policy).toEqual(IN_FORCE)
})

test('guard the option and stream forms of the unsafe methods throw', async ({ browserName: _ }, info) => {
  const { guarded, heard } = await check<{ ran: number; allowed: string[] }>(info.project.name, 'options')
  // An engine that takes no options ignores the argument: it cleans.
  expect(guarded.allowed.filter((l) => info.project.name === 'chromium' || !/: allowed $/.test(l))).toEqual([])
  if (info.project.name === 'chromium') expect(guarded.ran).toBeGreaterThan(0)
  expect(heard).toEqual([])
})

test('guard the safe HTML family, parseHTMLUnsafe and XSLT are absent', async ({ browserName: _ }, info) => {
  const { guarded } = await check<{ left: string[]; xslt: string; own: string; call: string; parse: string }>(info.project.name, 'removed')
  expect(guarded).toEqual({ left: [], xslt: 'undefined', own: 'TypeError', call: 'TypeError', parse: 'TypeError' })
})

test('guard a page still sets a script’s text and runs one of its own blobs', async ({ browserName: _ }, info) => {
  const { guarded } = await check<{ policy?: InForce }>(info.project.name, 'scripts')
  expect(guarded).toEqual({ text: 'allowed', content: 'allowed', src: 'allowed', loaded: 'loaded', ran: true })
})

test('guard every argument is read once', async ({ browserName: _ }, info) => {
  expect((await check<string[]>(info.project.name, 'read-once')).guarded).toEqual([])
})

test('guard cleaned markup makes no shadow root', async ({ browserName: _ }, info) => {
  expect((await check<string[]>(info.project.name, 'shadow-root-mode')).guarded).toEqual([])
})

test('guard a frame element that exists is given nothing to load', async ({ browserName: _ }, info) => {
  expect((await check<string[]>(info.project.name, 'frame-attributes')).guarded).toEqual([])
})

test('guard innerHTML on the root element keeps its head and body', async ({ browserName: _ }, info) => {
  const { guarded } = await check<Record<string, unknown[]>>(info.project.name, 'root-inner-html')
  const whole = ['head,body', 'k', 't', 'meta,title']
  for (const [where, shape] of Object.entries(guarded)) expect.soft(shape, where).toEqual(whole)
  expect(Object.keys(guarded)).toContain('live')
})

test('guard no page code runs while the cleaner parses', async ({ browserName: _ }, info) => {
  const { guarded, heard } = await check<{ ran: number; hooked: number; threw: string | null; overflowed: number; dirty: number; leaks: string[] } | string>(info.project.name, 'flag')
  expect(guarded).toMatchObject({ threw: null, dirty: 0, leaks: [] })
  const seen = guarded as { hooked: number; overflowed: number }
  expect(seen.hooked, 'page code ran during the calls at all').toBeGreaterThan(3)
  expect(seen.overflowed, 'some calls ran out of stack').toBeGreaterThan(0)
  expect(heard).toEqual([])
})
