/**
 * Round 3, W3: "Hew cannot open this kind of file." has a ledger row. The
 * general oracle (refusalLedger.test.ts) fails on a row nothing mints and on
 * a mint with no row, so this pins the row's shape; the implementer adds the
 * code to APP_ERROR_CODES (test/sourceScan.ts) in the same change.
 */
import { readFileSync } from 'node:fs'
import { resolve } from 'node:path'
import { describe, expect, it } from 'vitest'
import { APP_ERROR_CODES } from './test/sourceScan'

const read = (p: string) => readFileSync(resolve(__dirname, '../../', p), 'utf8')
const lines = (text: string) => text.split('\n').filter((l) => l !== '' && !l.startsWith('#')).map((l) => l.split('\t'))

describe('UnsupportedFileType ledger row', () => {
  it('the app mints the code UnsupportedFileType', () => {
    expect(APP_ERROR_CODES as readonly string[]).toContain('UnsupportedFileType')
  })

  it('has an environment row on every surface that raises it, like not_a_container, incomplete and missing_asset', () => {
    const row = lines(read('corpus/refusals/LEDGER.tsv')).find((c) => c[0] === 'unsupported_file_type')
    expect(row, 'LEDGER.tsv has no unsupported_file_type row').toBeDefined()
    expect(row?.slice(1, 4)).toEqual(['app:UnsupportedFileType', 'io', 'environment'])
    const surfaces = (row?.[4] ?? '').split(',').sort()
    expect(surfaces).toEqual(['Drop:toast', 'Handoff:toast', 'Import:toast', 'Open:toast', 'Shop Open:toast'])
  })

  it('counts in the environment budget, which the plugin index later raised by three (38 to 41) and the Linux preconnect refusal by one (42)', () => {
    const row = lines(read('corpus/refusals/BUDGET.tsv')).find((c) => c[0] === 'environment')
    expect(row?.[1]).toBe('42')
  })
})
