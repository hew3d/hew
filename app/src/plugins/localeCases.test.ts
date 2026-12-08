/* oxlint-disable lingui/no-unlocalized-strings -- test data. */
/**
 * `localText(text, lang, fallback)` (M5 D34, D35) over the shared table of
 * D36 (`crates/plugin-manifest/tests/locale_cases.json`), which the Rust
 * resolvers of the consent sheet and the registry read too. The chain is
 * fixed to `["en", default]`; `lookup` answers from the first catalog that
 * holds the key.
 */

import { readFileSync } from 'node:fs'
import { dirname, resolve } from 'node:path'
import { fileURLToPath } from 'node:url'
import { describe, expect, it } from 'vitest'
import { localText, type PluginLang } from './contributionView'
import type { LocalizableString } from './types'

const ROOT = resolve(dirname(fileURLToPath(import.meta.url)), '../../..')

interface Case {
  name: string
  text: LocalizableString
  catalogs: Record<string, Record<string, string>>
  default: string
  fallback: string
  expected: string
}

const table = JSON.parse(readFileSync(resolve(ROOT, 'crates/plugin-manifest/tests/locale_cases.json'), 'utf8')) as { cases: Case[] }

/** A catalog as the host keeps it: a map with no prototype. */
const own = (catalog: Record<string, string> | undefined): Record<string, string> => Object.assign(Object.create(null) as Record<string, string>, catalog ?? {})

/** The chain `['en', default]` without a repeat, over the case's catalogs. */
function langOf(c: Pick<Case, 'catalogs' | 'default'>): PluginLang {
  const chain = c.default === 'en' ? ['en'] : ['en', c.default]
  const catalogs = chain.map((tag) => own(c.catalogs[tag]))
  return {
    chain,
    lookup: (key) => {
      for (const catalog of catalogs) if (Object.hasOwn(catalog, key)) return catalog[key]
      return null
    },
  }
}

describe('the shared locale cases (D36)', () => {
  it('has the table', () => {
    expect(table.cases.length).toBeGreaterThanOrEqual(12)
  })

  for (const c of table.cases) {
    it(c.name, () => {
      expect(localText(c.text, langOf(c), c.fallback)).toBe(c.expected)
    })
  }
})

describe('localText beyond the table', () => {
  const lang = (chain: string[], messages: Record<string, string> = {}): PluginLang => ({
    chain,
    lookup: (key) => (Object.hasOwn(messages, key) ? messages[key] : null),
  })

  it('takes a by-locale map by the first tag of the chain, then en, then the first key by code point', () => {
    expect(localText({ en: 'E', de: 'D' }, lang(['de', 'en']), 'x')).toBe('D')
    expect(localText({ en: 'E', fr: 'F' }, lang(['de', 'en']), 'x')).toBe('E')
    expect(localText({ fr: 'F', de: 'D' }, lang(['ja']), 'x')).toBe('D')
    expect(localText({ a: 'x', B: 'y' }, lang([]), 'z')).toBe('y')
  })

  it('reads only the keys a manifest wrote', () => {
    expect(localText({ de: 'A' }, lang(['constructor']), 'x')).toBe('A')
    expect(localText({ de: 'A' }, lang(['toString']), 'x')).toBe('A')
  })

  it('resolves a key with no chain at all (a plugin with no locales) to the fallback', () => {
    expect(localText({ $t: 'k' }, lang([]), 'the.id')).toBe('the.id')
  })

  it('resolves a key from a later catalog than the first tag', () => {
    expect(localText({ $t: 'k' }, lang(['de', 'en'], { k: 'from the merge' }), 'x')).toBe('from the merge')
  })

  it('gives the fallback for a malformed key object', () => {
    for (const bad of [{ $t: 5 }, { $t: '' }, { $t: null }, { $t: ['k'] }]) {
      expect(localText(bad as unknown as LocalizableString, lang(['en'], { k: 'v', '': 'empty' }), 'fb'), JSON.stringify(bad)).toBe('fb')
    }
  })

  it('never throws on text that is not a manifest string', () => {
    for (const bad of [null, undefined, 5, [], true]) {
      expect(() => localText(bad as unknown as LocalizableString, lang(['en']), 'fb'), String(bad)).not.toThrow()
    }
  })
})
