/**
 * S37 oracle, second round: the ledger side of giving Scale and Tape Measure
 * the end-on lock's blocked state. This file only states what the ledger must
 * say; it edits none of corpus/refusals.
 *
 * What the ledger structure wants (corpus/refusals/LEDGER.tsv, checked by
 * refusalLedger.test.ts): ONE row per refusal name, and `surfaces` is that
 * row's comma-separated list of `<Surface>:<suffix>`. Scale and Tape Measure
 * raise the SAME refusal (`LockEndOn`, row `lock_end_on`, class prevented), so
 * the implementer EXTENDS that row's surfaces to
 *     Line:blocked,Move:blocked,Scale:blocked,Tape Measure:blocked
 * and does not add rows. `BUDGET.tsv` stays as it is (the prevented count
 * counts rows, not surfaces), and the row's note no longer says Scale and
 * Tape Measure "are not covered yet".
 *
 * Deliberately NOT asserted (the implementer of the first round found them
 * wrong in refusalLedger.endOn.test.ts): that a ja translation exists and
 * that the pseudo-LOCALE catalog has the entry. Both catalogs are empty by
 * design for this string, and no copy changes here: Scale and Tape Measure
 * show the very same reason, so no new msgid is added or checked.
 */

import { readFileSync } from 'node:fs'
import { dirname, resolve } from 'node:path'
import { fileURLToPath } from 'node:url'
import { describe, expect, it } from 'vitest'
import { LEDGER_COLUMNS, LEDGER_PATH } from './test/refusalLedger'

const REPO_ROOT = resolve(dirname(fileURLToPath(import.meta.url)), '../..')
const read = (path: string): string => readFileSync(resolve(REPO_ROOT, path), 'utf8')

function ledgerRows(): Array<Record<string, string>> {
  const lines = read(LEDGER_PATH).split('\n').filter((l) => l !== '' && !l.startsWith('#'))
  const [, ...rows] = lines
  return rows.map((l) => {
    const cells = l.split('\t')
    return Object.fromEntries(LEDGER_COLUMNS.map((c, i) => [c, cells[i]]))
  })
}

describe('the end-on lock blocked state on Scale and Tape Measure: ledger', () => {
  const rows = ledgerRows()
  const row = rows.find((r) => r.name === 'lock_end_on')

  it('the one lock_end_on row lists Scale:blocked and Tape Measure:blocked next to Line and Move', () => {
    expect(row, 'row lock_end_on').toBeDefined()
    const surfaces = row!.surfaces.split(',')
    expect(surfaces).toEqual(expect.arrayContaining(['Line:blocked', 'Move:blocked', 'Scale:blocked', 'Tape Measure:blocked']))
    expect(surfaces.every((s) => /^[A-Za-z/ ]+:blocked$/.test(s))).toBe(true)
    expect(new Set(surfaces).size).toBe(surfaces.length)
  })

  it('it is still one row: no second row carries these surfaces and the origin is minted once', () => {
    expect(rows.filter((r) => r.surfaces.split(',').includes('Scale:blocked'))).toHaveLength(1)
    expect(rows.filter((r) => r.surfaces.split(',').includes('Tape Measure:blocked'))).toHaveLength(1)
    expect(rows.filter((r) => r.origin === 'app:LockEndOn')).toHaveLength(1)
    expect(row!.class).toBe('prevented')
    expect(row!.adapts).toBe('no')
  })

  it('the note no longer calls Scale and Tape Measure uncovered and names them', () => {
    expect(row!.note).not.toMatch(/not covered yet/i)
    expect(row!.note).toMatch(/Scale/)
    expect(row!.note).toMatch(/Tape Measure/)
  })

  it.each([
    ['ScaleTool', 'app/src/tools/ScaleTool.ts'],
    ['TapeMeasureTool', 'app/src/tools/TapeMeasureTool.ts'],
  ])('%s carries the state the surface claims (a blockedReason member)', (_n, path) => {
    const src = read(path)
    expect(src).toMatch(/blockedReason\s*\(/)
  })
})
