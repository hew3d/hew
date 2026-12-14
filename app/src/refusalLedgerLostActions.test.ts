/**
 * Lost-actions ledger rows: document_busy is prevented (its busy notice
 * surface is gone), and three typed-path refusals are prevented rows. The
 * general oracle (refusalLedger.test.ts) fails on a row nothing mints and on
 * a mint with no row, so this pins each row's shape and the budget counts.
 */
import { readFileSync } from 'node:fs'
import { resolve } from 'node:path'
import { describe, expect, it } from 'vitest'
import { APP_ERROR_CODES } from './test/sourceScan'

const read = (p: string) => readFileSync(resolve(__dirname, '../../', p), 'utf8')
const lines = (text: string) => text.split('\n').filter((l) => l !== '' && !l.startsWith('#')).map((l) => l.split('\t'))

const ledger = lines(read('corpus/refusals/LEDGER.tsv'))
const budget = lines(read('corpus/refusals/BUDGET.tsv'))

describe('lost-actions ledger rows', () => {
  it('the app mints the three new codes', () => {
    for (const code of ['RetypeEnded', 'TypedValueUnused', 'TypedZeroDistance']) {
      expect(APP_ERROR_CODES as readonly string[]).toContain(code)
    }
  })

  it.each([
    ['retype_ended', 'app:RetypeEnded'],
    ['typed_value_unused', 'app:TypedValueUnused'],
    ['typed_zero_distance', 'app:TypedZeroDistance'],
  ])('%s is a prevented row on the measurement box, area io, like image_unusable', (name, origin) => {
    const row = ledger.find((c) => c[0] === name)
    expect(row, `LEDGER.tsv has no ${name} row`).toBeDefined()
    expect(row?.slice(1, 6)).toEqual([origin, 'io', 'prevented', 'measurement box:blocked', 'no'])
    expect(row?.[6]).toBe('no')
    expect(row?.slice(7, 11)).toEqual(['-', '-', '-', '-'])
    expect(row?.[11]?.length ?? 0).toBeGreaterThan(0)
  })

  it('document_busy is prevented with the disabled and blocked surfaces, and no busy notice', () => {
    const row = ledger.find((c) => c[0] === 'document_busy')
    expect(row?.[3]).toBe('prevented')
    const surfaces = row?.[4].split(',') ?? []
    expect(surfaces).toContain('keyboard shortcuts:blocked')
    expect(surfaces).toContain('viewport:blocked')
    expect(surfaces).toContain('menus:disabled+why')
    expect(surfaces.some((s) => s.startsWith('busy notice'))).toBe(false)
  })

  it('the budget counts late 106 and prevented 8', () => {
    const count = (cls: string) => budget.find((c) => c[0] === cls)?.[1]
    expect(count('late')).toBe('106')
    expect(count('prevented')).toBe('8')
  })
})
