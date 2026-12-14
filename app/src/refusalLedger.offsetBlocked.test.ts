/**
 * The `region_touches_hole` ledger row: the Offset tool shows it blocked
 * before the click. The class stays `unbuilt` (a valid result exists, so the
 * refusal is not `prevented`); the row gains the surface `Offset:blocked`.
 */
import { readFileSync } from 'node:fs'
import { dirname, resolve } from 'node:path'
import { fileURLToPath } from 'node:url'
import { describe, it, expect } from 'vitest'
import { LEDGER_COLUMNS, LEDGER_PATH } from './test/refusalLedger'

const REPO_ROOT = resolve(dirname(fileURLToPath(import.meta.url)), '../..')

describe('ledger row region_touches_hole', () => {
  const lines = readFileSync(resolve(REPO_ROOT, LEDGER_PATH), 'utf8')
    .split('\n')
    .filter((l) => l !== '' && !l.startsWith('#'))
  const [, ...rows] = lines
  const cells = rows.map((l) => l.split('\t')).find((c) => c[0] === 'region_touches_hole')
  const row = cells === undefined ? undefined : Object.fromEntries(LEDGER_COLUMNS.map((c, i) => [c, cells[i]]))

  it('exists and stays class unbuilt', () => {
    expect(row, 'row region_touches_hole').toBeDefined()
    expect(row!.class).toBe('unbuilt')
  })

  it('lists the surface Offset:blocked', () => {
    expect(row!.surfaces.split(',')).toContain('Offset:blocked')
  })
})
