// The one reason sentence of the touching-holes row, in every shipped
// catalog. The source sentence is the msgid; de and ar carry the approved
// translation; the old per-case sentence is gone from every catalog.
import { describe, expect, it } from 'vitest'
import { readFileSync } from 'node:fs'
import { resolve, dirname } from 'node:path'
import { fileURLToPath } from 'node:url'

const { parsePo } = await import('../scripts/po.mjs')
const here = dirname(fileURLToPath(import.meta.url))

const OLD =
  "A hole that goes all the way through can't touch another one along a line; push less than the full thickness."
const EN =
  'Pushing all the way through here would leave walls that touch along a single line, which a solid can’t have. Push less than the full thickness.'
const DE =
  'Wenn Sie hier ganz durchdrücken, berühren sich Wände nur entlang einer einzigen Linie, und das kann ein Körper nicht haben. Drücken Sie weniger als die volle Dicke.'
const AR =
  'الدفع حتى النهاية هنا سيترك جدرانًا تتلامس على خط واحد فقط، وهذا غير ممكن في مجسّم. ادفع أقل من السماكة الكاملة.'

const entries = (loc: string) =>
  parsePo(readFileSync(resolve(here, 'locales', loc, 'messages.po'), 'utf8')) as {
    msgid: string
    msgstr: string
  }[]

describe('touching-holes reason sentence in the catalogs', () => {
  for (const loc of ['en', 'de', 'ar', 'ja', 'pseudo-LOCALE']) {
    it(`${loc}: the old sentence is no longer a message`, () => {
      expect(entries(loc).some((e) => e.msgid === OLD)).toBe(false)
    })
    it(`${loc}: the new sentence is a message`, () => {
      expect(entries(loc).some((e) => e.msgid === EN)).toBe(true)
    })
  }
  it('en translates it to itself', () => {
    expect(entries('en').find((e) => e.msgid === EN)?.msgstr).toBe(EN)
  })
  it('de has the approved German sentence', () => {
    expect(entries('de').find((e) => e.msgid === EN)?.msgstr).toBe(DE)
  })
  it('ar has the approved Arabic sentence', () => {
    expect(entries('ar').find((e) => e.msgid === EN)?.msgstr).toBe(AR)
  })
})
