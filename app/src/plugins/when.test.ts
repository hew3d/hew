/* oxlint-disable lingui/no-unlocalized-strings -- test data. */
import { readFileSync } from 'node:fs'
import { dirname, join, resolve } from 'node:path'
import { fileURLToPath } from 'node:url'
import { beforeEach, describe, expect, it } from 'vitest'
import { requiresPreview } from '../test/requiresPreview'
import { deriveSelection, evaluateWhen, parseWhen, WHEN_IDENTIFIERS, type WhenContext } from './when'

beforeEach((ctx) => requiresPreview(ctx, 'plugins'))

// The cases the manifest crate reads too; the file's `_about` key describes
// its layout.
const ROOT = resolve(dirname(fileURLToPath(import.meta.url)), '../../..')
const cases = JSON.parse(readFileSync(join(ROOT, 'crates/plugin-manifest/tests/golden/when-cases.json'), 'utf8')) as {
  _about: { identifiers: Record<string, string> }
  contexts: Record<string, WhenContext>
  parse: { expr: string; ok: boolean; why?: string }[]
  eval: { expr: string; ctx: string; result: boolean }[]
  derive: { entries: string[]; count: number; kind: string; kinds: string[] }[]
}

const short = (s: string) => JSON.stringify(s.length > 60 ? `${s.slice(0, 60)}...` : s)

describe('the shared when cases', () => {
  it('holds every section', () => {
    for (const section of [cases.parse, cases.eval, cases.derive]) expect(section.length).toBeGreaterThan(0)
  })

  it('names the identifiers and types the cases list', () => {
    const listed = Object.entries(cases._about.identifiers).map(([name, about]) => [
      name,
      about.startsWith('set of strings:') ? 'set' : about.slice(0, about.indexOf(':')),
    ])
    expect([...WHEN_IDENTIFIERS].map(([name, id]) => [name, id.type])).toEqual(listed)
  })

  it.each(cases.parse.map((c, i) => ({ ...c, i, name: short(c.expr) })))('parse $i: $name is ok=$ok', ({ expr, ok }) => {
    expect(parseWhen(expr).ok).toBe(ok)
  })

  it.each(cases.eval.map((c, i) => ({ ...c, i, name: short(c.expr) })))(
    'eval $i: $name in $ctx is $result',
    ({ expr, ctx, result }) => {
      const parsed = parseWhen(expr)
      if (!parsed.ok) throw new Error(parsed.why)
      const context = cases.contexts[ctx]
      expect(context).toBeDefined()
      expect(evaluateWhen(parsed.expr, context)).toBe(result)
    },
  )

  it.each(cases.derive.map((c) => ({ ...c, name: c.entries.join(',') })))(
    'derives the selection of [$name]',
    ({ entries, count, kind, kinds }) => {
      expect(deriveSelection(entries)).toEqual({ count, kind, kinds })
    },
  )
})

describe('parseWhen on arbitrary input', () => {
  const PIECES = [
    '||', '&&', '==', '!=', '!', '=', '(', ')', '[', ']', ',', ' ', '\t', '\n', 'in', 'true', 'false',
    ...WHEN_IDENTIFIERS.keys(),
    'nope', 'constructor', '__proto__', 'toString', '.', '-', '0', '1234567890', "'", '"', '\\', "'a'",
    'é', '\0', '\u{1F600}', '\ud800', '\udc00',
  ]

  /** A seeded generator (mulberry32), so a failure repeats. */
  function random(seed: number): (below: number) => number {
    let state = seed
    return (below) => {
      state = (state + 0x6d2b79f5) | 0
      let t = Math.imul(state ^ (state >>> 15), 1 | state)
      t = (t + Math.imul(t ^ (t >>> 7), 61 | t)) ^ t
      return (((t ^ (t >>> 14)) >>> 0) / 4294967296) * below | 0
    }
  }

  /** Parses, and evaluates what parses: neither may throw. */
  function exercise(source: string): boolean {
    try {
      const parsed = parseWhen(source)
      if (!parsed.ok) return false
      for (const context of Object.values(cases.contexts)) {
        expect(typeof evaluateWhen(parsed.expr, context)).toBe('boolean')
      }
      return true
    } catch (error) {
      throw new Error(`threw on ${JSON.stringify(source)}`, { cause: error })
    }
  }

  it('never throws on pieces of the language or on any code units', () => {
    const next = random(0x5eed)
    let parsed = 0
    for (let round = 0; round < 20_000; round++) {
      const length = next(round % 50 === 0 ? 300 : 12)
      const source = Array.from({ length }, () =>
        next(8) === 0 ? String.fromCharCode(next(0x10000)) : PIECES[next(PIECES.length)],
      ).join('')
      if (exercise(source)) parsed++
    }
    // The soup does reach past the refusals.
    expect(parsed).toBeGreaterThan(0)
  })

  it('never throws on one piece repeated to the deepest nesting and past it', () => {
    for (const piece of PIECES) {
      for (const count of [1, 2, 254, 255, 508, 512, 513, 20_000]) {
        exercise(piece.repeat(count))
        exercise(`${piece.repeat(count)}true`)
      }
    }
  })

  it('takes no property of an object for a name', () => {
    for (const word of ['constructor', '__proto__', 'toString', 'hasOwnProperty']) {
      expect(parseWhen(word).ok).toBe(false)
    }
  })
})
