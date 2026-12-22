/**
 * Round 3, W2: the Place Image downscale failure has a ledger row. The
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

describe('ImageUnusable ledger row', () => {
  it('the app mints the code ImageUnusable', () => {
    expect(APP_ERROR_CODES as readonly string[]).toContain('ImageUnusable')
  })

  it('has an environment row on Place Image:toast, like not_a_container, incomplete and missing_asset', () => {
    const row = lines(read('corpus/refusals/LEDGER.tsv')).find((c) => c[0] === 'image_unusable')
    expect(row, 'LEDGER.tsv has no image_unusable row').toBeDefined()
    expect(row?.slice(1, 5)).toEqual(['app:ImageUnusable', 'io', 'environment', 'Place Image:toast'])
  })

  it('counts in the environment budget, which the plugin index later raised by three (38 to 41) and the Linux preconnect refusal by one (42)', () => {
    const row = lines(read('corpus/refusals/BUDGET.tsv')).find((c) => c[0] === 'environment')
    expect(row?.[1]).toBe('42')
  })
})
