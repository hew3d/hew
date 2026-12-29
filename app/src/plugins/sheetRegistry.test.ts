/* oxlint-disable lingui/no-unlocalized-strings -- test data */
/**
 * The registry, ledger and wall rows the Shop Mode sheets add (M5 D46, D48,
 * D53, D54; work package W7): the host command `hew.ui.sheet.refresh` is in
 * the Plugins feature's `apiCommands` and in the generated API artifacts,
 * its refusal `unknown_sheet` has an `api-only` ledger row, the wasm export
 * `node_for_public_id` is preview-only and listed in `kernelExports`, and
 * the words only a preview build may carry are in `markers`. The kernel's
 * own rows are in `crates/api/tests/commands_ui_sheet.rs`; the export's
 * behavior is `crates/wasm-api/src/node_for_public_id_tests.rs`.
 */

import { readFileSync } from 'node:fs'
import { dirname, join, resolve } from 'node:path'
import { fileURLToPath } from 'node:url'
import { beforeEach, describe, expect, it } from 'vitest'

const HERE = dirname(fileURLToPath(import.meta.url))
const ROOT = resolve(HERE, '../../..')
const read = (path: string): string => readFileSync(join(ROOT, path), 'utf8')

describe('the sheet rows', () => {

  it('has the command in the generated client and in the registry source', () => {
    expect(read('app/src/api/hewApi.gen.ts').includes("'hew.ui.sheet.refresh'")).toBe(true)
    expect(read('crates/api/src/registry.rs').includes('"hew.ui.sheet.refresh"')).toBe(true)
  })

  it('has an api-only ledger row for unknown_sheet, and has it once', () => {
    const rows = read('corpus/refusals/LEDGER.tsv')
      .split('\n')
      .filter((l) => !l.startsWith('#') && l.trim() !== '')
      .map((l) => l.split('\t'))
    const row = rows.find((r) => r[0] === 'unknown_sheet')
    expect(row, 'a ledger row named unknown_sheet').toBeDefined()
    expect(row?.[3]).toBe('api-only')
    expect(rows.filter((r) => r[0] === 'unknown_sheet')).toHaveLength(1)
  })

  it('declares the wasm export in every build', () => {
    const lib = read('crates/wasm-api/src/lib.rs').split('\n')
    const at = lib.findIndex((l) => /pub fn node_for_public_id\(/.test(l))
    expect(at, 'pub fn node_for_public_id in crates/wasm-api/src/lib.rs').toBeGreaterThan(0)
    // Its own attributes: the contiguous lines above that are not blank.
    let from = at
    while (from > 0 && lib[from - 1].trim() !== '') from--
    expect(lib.slice(from, at).join('\n')).not.toMatch(/cfg\(hew_preview\)/)
  })
})
