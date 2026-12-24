/**
 * S37 oracle: the ledger row and the copy of the END-ON lock blocked state.
 *
 * The implementer ADDS the row to corpus/refusals/LEDGER.tsv, raises the
 * `prevented` count in BUDGET.tsv, and puts the reason into the catalogs;
 * this file only states what they must look like. It edits none of them.
 *
 * Row (proposed in results/S37-red-recon.md):
 *   name `lock_end_on` (= ledgerKey('LockEndOn')), origin `app:LockEndOn`,
 *   class `prevented`, surfaces `Line:blocked,Move:blocked[,...]` (one
 *   `<Tool>:blocked` per tool that gets the state), adapts `no`.
 * The code is minted the way the scraper reads it, e.g. a
 * `new Error('LockEndOn: …')` carrier in the shared helper, so the universe
 * and the ledger agree (the "repository" tests in refusalLedger.test.ts).
 */

import { existsSync, readFileSync } from 'node:fs'
import { dirname, resolve } from 'node:path'
import { fileURLToPath } from 'node:url'
import { describe, expect, it } from 'vitest'
import { BUDGET_PATH, LEDGER_COLUMNS, LEDGER_PATH, collectUniverse } from './test/refusalLedger'

const REPO_ROOT = resolve(dirname(fileURLToPath(import.meta.url)), '../..')
const read = (path: string): string => readFileSync(resolve(REPO_ROOT, path), 'utf8')

const REASON_EN =
  'The pointer can’t set a length along this lock from here. Type one, point at something to match it, or use Orbit to change the view.'
const REASON_DE =
  'Von hier aus kann der Zeiger entlang der gesperrten Richtung keine Länge festlegen. Geben Sie eine ein, zeigen Sie auf etwas, um es zu übernehmen, oder ändern Sie die Ansicht mit Orbit.'
const REASON_AR =
  'لا يستطيع المؤشر تحديد طول على الاتجاه المثبت من هنا. اكتب طولًا، أو أشر إلى شيء لمطابقته، أو غيّر العرض بأداة دوران.'

function ledgerRows(): Array<Record<string, string>> {
  const lines = read(LEDGER_PATH).split('\n').filter((l) => l !== '' && !l.startsWith('#'))
  const [, ...rows] = lines
  return rows.map((l) => {
    const cells = l.split('\t')
    return Object.fromEntries(LEDGER_COLUMNS.map((c, i) => [c, cells[i]]))
  })
}

describe('the end-on lock blocked state: ledger row', () => {
  const row = ledgerRows().find((r) => r.name === 'lock_end_on')

  it('has its row: prevented, app-minted, no adaptation', () => {
    expect(row, 'row lock_end_on in corpus/refusals/LEDGER.tsv').toBeDefined()
    expect(row!.origin).toMatch(/^app:/)
    // The area the ledger gives drawing-tool pointer rows (degenerate_segment, not_in_plane, point_off_plane, drawing_keeps_tags).
    expect(row!.area).toBe('sketch')
    expect(row!.class).toBe('prevented')
    expect(row!.adapts).toBe('no')
  })

  it('names a <Tool>:blocked surface for every tool that gets the state, at least Line and Move', () => {
    expect(row, 'row lock_end_on').toBeDefined()
    const surfaces = row!.surfaces.split(',')
    expect(surfaces.every((s) => /^[A-Za-z/ ]+:blocked$/.test(s))).toBe(true)
    expect(surfaces).toContain('Line:blocked')
    expect(surfaces).toContain('Move:blocked')
  })

  it('is counted in the budget: the prevented count equals the prevented rows', () => {
    const budget = new Map(
      read(BUDGET_PATH).split('\n').filter((l) => l !== '' && !l.startsWith('#')).map((l) => l.split('\t') as [string, string]),
    )
    const prevented = ledgerRows().filter((r) => r.class === 'prevented').length
    expect(prevented).toBeGreaterThanOrEqual(1)
    expect(budget.get('prevented')).toBe(String(prevented))
  })

  it('is in the universe: the code is minted where the scraper reads it', () => {
    const universe = collectUniverse(REPO_ROOT)
    expect(universe.get('lock_end_on')?.origins ?? []).toContain('app:LockEndOn')
    // A scan of the repository's sources, the same limit refusalLedger.test.ts gives it.
  }, 20_000)
})

describe('the end-on lock blocked state: copy', () => {
  function entry(locale: string): { msgid: string; msgstr: string } | null {
    const path = `app/src/locales/${locale}/messages.po`
    if (!existsSync(resolve(REPO_ROOT, path))) return null
    const lines = read(path).split('\n')
    const i = lines.findIndex((l) => l === `msgid "${REASON_EN}"`)
    if (i < 0) return null
    const m = /^msgstr "(.*)"$/.exec(lines[i + 1] ?? '')
    return m === null ? null : { msgid: REASON_EN, msgstr: m[1] }
  }

  it('en: the catalog carries the exact reason (typographic apostrophe) as its own translation', () => {
    expect(entry('en')?.msgstr).toBe(REASON_EN)
  })
  it('de: the approved German', () => {
    expect(entry('de')?.msgstr).toBe(REASON_DE)
  })
  it('ar: the approved Arabic', () => {
    expect(entry('ar')?.msgstr).toBe(REASON_AR)
  })
})
