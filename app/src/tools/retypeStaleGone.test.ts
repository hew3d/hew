/**
 * lost-actions D41 and D42: the helper that built the stale-retype toast and
 * every toast it stood for are gone from the tree, along with Move's and
 * Rotate's array toasts and Position Texture's. A window that ended says so in
 * the measurement box (`RetypeEnded`) or, for Position Texture, in the cursor
 * hint; nothing toasts "Dimension entry ended".
 *
 * This reads every `.ts` and `.tsx` file under `app/src`, tests included, and
 * names each file that still has one of the pieces. The catalogs under
 * `locales` are not read: `pnpm --dir app i18n:extract` drops their old entries.
 */

import { readdirSync, readFileSync, statSync } from 'node:fs'
import { dirname, join, relative } from 'node:path'
import { fileURLToPath } from 'node:url'
import { describe, expect, it } from 'vitest'

const SRC = join(dirname(fileURLToPath(import.meta.url)), '..')
const SELF = fileURLToPath(import.meta.url)

function* sources(dir: string): Generator<string> {
  for (const name of readdirSync(dir)) {
    if (name === 'locales' || name === 'node_modules' || name === 'wasm') continue
    const path = join(dir, name)
    if (statSync(path).isDirectory()) yield* sources(path)
    else if (/\.(ts|tsx)$/.test(name) && !name.endsWith('.d.ts')) yield path
  }
}

/** Written in pieces so this file does not match itself. */
const PIECES: Array<[string, string]> = [
  ['the stale-message helper', 'retype' + 'StaleMessage'],
  ['the Dimension toast', 'Dimension entry' + ' ended'],
  ['the Array toast', 'Array entry' + ' ended'],
  ['a retype window\'s "model changed since the shape was drawn" toast', 'model changed' + ' since the'],
  ['Position Texture\'s "model changed since positioning started" toast', 'model changed' + ' since positioning'],
]

describe('the stale-retype toasts are gone (D41, D42)', () => {
  const files = [...sources(SRC)].filter((f) => f !== SELF)

  it('reads the tree: the retype window is among the files', () => {
    expect(files.some((f) => f.endsWith('retypeWindow.ts'))).toBe(true)
    expect(files.length).toBeGreaterThan(300)
  })

  it.each(PIECES)('%s is nowhere under app/src', (_label, text) => {
    const found = files.filter((f) => readFileSync(f, 'utf8').includes(text)).map((f) => relative(SRC, f))
    expect(found).toEqual([])
  })
})
