/**
 * The preview policies let a `blob:` script run, so that a plugin window can
 * run its package's scripts. That is safe only while the app itself never
 * makes a blob that runs: a script, or a document. This reads every app
 * source and fails on one that both makes blob URLs and names such a type.
 *
 * The plugin boot script makes script blobs inside its own sandboxed frame;
 * it is built from `sdk/plugin`, which is not the app. The engine probe
 * (`plugins/probe`) is a developer harness that no build ships.
 */

import { readdirSync, readFileSync, statSync } from 'node:fs'
import { dirname, join, relative, sep } from 'node:path'
import { fileURLToPath } from 'node:url'
import { describe, expect, it } from 'vitest'

const SRC = dirname(fileURLToPath(import.meta.url))
const PROBE = join('plugins', 'probe') + sep

function* sources(dir: string): Generator<string> {
  for (const name of readdirSync(dir)) {
    const path = join(dir, name)
    if (statSync(path).isDirectory()) yield* sources(path)
    else if (/\.(ts|tsx|js|jsx|mjs)$/.test(name) && !/\.(test|spec)\.[a-z]+$/.test(name) && !name.endsWith('.d.ts')) yield path
  }
}

const MAKES_URL = /\bcreateObjectURL\b/
/** A type a browser would run, or open as a document that can run script. */
const RUNNABLE = /['"`](?:(?:text|application)\/(?:x-)?(?:javascript|ecmascript)|text\/html|text\/xml|application\/(?:xhtml\+xml|xml))\b/i

describe('app sources', () => {
  const files = [...sources(SRC)].filter((f) => !relative(SRC, f).startsWith(PROBE) && !f.endsWith(`${sep}boot-1.js`))

  it('are read: the ones that make blob URLs are among them', () => {
    expect(files.filter((f) => MAKES_URL.test(readFileSync(f, 'utf8'))).length).toBeGreaterThan(3)
  })

  it('never make a blob URL of a script or an HTML document', () => {
    const found = files.filter((f) => {
      const text = readFileSync(f, 'utf8')
      return MAKES_URL.test(text) && RUNNABLE.test(text)
    })
    expect(found.map((f) => relative(SRC, f))).toEqual([])
  })

  it('would see one', () => {
    for (const line of ["new Blob([code], { type: 'text/javascript' })", 'new Blob([page], { type: "text/html;charset=utf-8" })', "const T = 'application/xhtml+xml'"]) {
      expect(RUNNABLE.test(line), line).toBe(true)
    }
    expect(RUNNABLE.test("new Blob([png], { type: 'image/png' })")).toBe(false)
  })
})
