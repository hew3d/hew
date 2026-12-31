// The sliver reason of the `non_manifold_result` row: a blind push whose
// verdict is blocked with code NonManifoldResult and this sentence shows
// the sentence (translated), while any other NonManifoldResult keeps the
// row's general copy. de, ar and ja carry the approved translation.
import { describe, expect, it } from 'vitest'
import { readFileSync } from 'node:fs'
import { resolve, dirname } from 'node:path'
import { fileURLToPath } from 'node:url'
import { detailCopyKeys, detailCopySource, kernelErrorMessage } from './kernelErrors'

const { parsePo } = await import('../scripts/po.mjs')
const here = dirname(fileURLToPath(import.meta.url))

const EN =
  'Pushing this shape would leave a sliver joined to the solid only along its edges. Push the small shape next to it as well, or erase the line between them.'
const DE =
  'Wenn Sie diese Form drücken, bleibt ein schmaler Streifen, der nur entlang seiner Kanten mit dem Volumenkörper verbunden ist. Drücken Sie die kleine Form daneben ebenfalls, oder löschen Sie die Linie zwischen beiden.'
const AR =
  'دفع هذا الشكل سيترك شريحة متصلة بالمجسّم المصمت على امتداد حوافها فقط. ادفع الشكل الصغير المجاور له أيضًا، أو امسح الخط الفاصل بينهما.'
const JA =
  'この形状を押し込むとエッジだけでソリッドにつながる細片が残ります。隣の小さな形状も押し込むか、間の線を消去してください。'

const entries = (loc: string) =>
  parsePo(readFileSync(resolve(here, 'locales', loc, 'messages.po'), 'utf8')) as {
    msgid: string
    msgstr: string
  }[]

describe('the sliver reason', () => {
  it('is the case copy NonManifoldResult/sliver, with the exact English sentence', () => {
    expect(detailCopyKeys()).toContain('NonManifoldResult/sliver')
    expect(detailCopySource('NonManifoldResult/sliver')).toBe(EN)
  })
  it('is what NonManifoldResult shows when the verdict carries the sentence', () => {
    expect(kernelErrorMessage('NonManifoldResult', EN)).toBe(EN)
  })
  it('leaves every other NonManifoldResult with the general copy', () => {
    const general = kernelErrorMessage('NonManifoldResult', '')
    expect(general).not.toBe(EN)
    expect(kernelErrorMessage('NonManifoldResult', 'edge shared by 3+ faces')).toBe(general)
  })
  it('is not picked by another code carrying the same sentence', () => {
    expect(kernelErrorMessage('TouchingHolesThrough', EN)).not.toBe(EN)
  })
  for (const loc of ['en', 'de', 'ar', 'ja', 'pseudo-LOCALE']) {
    it(`${loc}: the sentence is a message`, () => {
      expect(entries(loc).some((e) => e.msgid === EN)).toBe(true)
    })
  }
  it('de has the approved German sentence', () => {
    expect(entries('de').find((e) => e.msgid === EN)?.msgstr).toBe(DE)
  })
  it('ar has the approved Arabic sentence', () => {
    expect(entries('ar').find((e) => e.msgid === EN)?.msgstr).toBe(AR)
  })
  it('ja has the Japanese sentence', () => {
    expect(entries('ja').find((e) => e.msgid === EN)?.msgstr).toBe(JA)
  })
})
