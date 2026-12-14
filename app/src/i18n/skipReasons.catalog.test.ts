/* oxlint-disable lingui/no-unlocalized-strings -- test fixtures: catalog text */
import { readFileSync } from 'node:fs'
import { dirname, resolve } from 'node:path'
import { fileURLToPath } from 'node:url'
import { describe, expect, it } from 'vitest'

// The .po reader is a plain Node script module shared by the i18n scripts.
const { parsePo } = await import('../../scripts/po.mjs')

const root = resolve(dirname(fileURLToPath(import.meta.url)), '..')

function catalog(locale: string): Map<string, string> {
  const text = readFileSync(resolve(root, 'locales', locale, 'messages.po'), 'utf8')
  return new Map((parsePo(text) as Array<{ msgid: string; msgstr: string }>).map((e) => [e.msgid, e.msgstr]))
}

// English source text (the catalog ids) -> German, Arabic. Wording is
// the maintainer's ruling; none of it is edited to fit an implementation.
const SKIP_REASONS: Array<[string, string, string]> = [
  [
    'Its faces don’t close up into a solid.',
    'Die Flächen schließen sich nicht zu einem Körper.',
    'أوجهه لا تنغلق لتشكّل مجسّمًا.',
  ],
  [
    'One of its faces is too complex to split into flat pieces.',
    'Eine der Flächen ist zu komplex, um sie in ebene Teile zu zerlegen.',
    'أحد أوجهه معقّد جدًا ولا يمكن تقسيمه إلى أجزاء مسطحة.',
  ],
  [
    'One of its faces isn’t flat.',
    'Eine der Flächen ist nicht eben.',
    'أحد أوجهه غير مسطح.',
  ],
]

describe('skip-reason catalog entries', () => {
  const de = catalog('de')
  const ar = catalog('ar')
  it.each(SKIP_REASONS)('%s is translated into German and Arabic', (en, deText, arText) => {
    expect(de.get(en), 'de').toBe(deText)
    expect(ar.get(en), 'ar').toBe(arText)
  })
})

// Ruling A4: the Arabic faces-split sentence, zero reading as few. The
// catalog id is the English plural, which the recast does not change.
describe('Arabic faces-split sentence (ruling A4)', () => {
  const ar = catalog('ar')
  const id = [...ar.keys()].find((k) => k.includes('wasn’t flat, so Hew split it'))
  it('has an entry', () => {
    expect(id).toBeDefined()
  })
  it.each([
    'قسّم Hew وجهًا واحدًا غير مسطح إلى أجزاء مسطحة. لم تتحرك زواياه.',
    'قسّم Hew وجهين غير مسطحين إلى أجزاء مسطحة. لم تتحرك زواياهما.',
    'قسّم Hew # أوجه غير مسطحة إلى أجزاء مسطحة. لم تتحرك زواياها.',
    'قسّم Hew # وجهًا غير مسطح إلى أجزاء مسطحة. لم تتحرك زواياها.',
    'قسّم Hew # وجه غير مسطح إلى أجزاء مسطحة. لم تتحرك زواياها.',
  ])('carries the ruled form: %s', (form) => {
    expect(ar.get(id ?? '')).toContain(form)
  })
  it('reads zero as few', () => {
    expect(ar.get(id ?? '')).toMatch(/zero \{قسّم Hew # أوجه غير مسطحة/)
  })
})
