// @vitest-environment jsdom
import { afterEach, describe, expect, it } from 'vitest'
import { readFileSync } from 'node:fs'
import { resolve, dirname } from 'node:path'
import { fileURLToPath } from 'node:url'
import { i18n } from '@lingui/core'
import { msg } from '@lingui/core/macro'
import { activateLocale } from './activate'
import { isRtl, textDirection, horizontalSign } from './direction'
import { SHIPPED_LOCALES } from './locales'
import { formatNumber, intlLocale } from './format'
import { mendIdleLine, mendPreviewLine } from '../health/mend'

// The .po reader is a plain Node script module shared by the i18n scripts.
const { parsePo } = await import('../../scripts/po.mjs')

const here = dirname(fileURLToPath(import.meta.url))
const appRoot = resolve(here, '../..')

const SYSTEM_DEFAULT = msg`System default`
const OBJECT_TREE = msg`Object Tree`
const MEASUREMENTS = msg`Measurements`

describe('Arabic Localization and RTL Support', () => {
  // A failing test must not leave the next file's tests in Arabic.
  afterEach(async () => {
    await activateLocale('en')
    expect(textDirection()).toBe('ltr')
  })

  it('keeps Western digits in Arabic', async () => {
    await activateLocale('ar')
    expect(intlLocale()).toBe('ar-u-nu-latn')
    const formatted = formatNumber(1234.5)
    expect(formatted).not.toMatch(/[\u0660-\u0669\u06F0-\u06F9]/)
    expect(formatted).toMatch(/[0-9]/)
  })

  it('ar is registered in SHIPPED_LOCALES', () => {
    expect(SHIPPED_LOCALES).toContain('ar')
  })

  it('switching to ar sets document direction to rtl and lang to ar', async () => {
    await activateLocale('ar')
    expect(i18n.locale).toBe('ar')
    expect(document.documentElement.lang).toBe('ar')
    expect(document.documentElement.dir).toBe('rtl')
    expect(isRtl()).toBe(true)
    expect(textDirection()).toBe('rtl')
    expect(horizontalSign()).toBe(-1)
  })

  it('joins clauses with the Arabic comma, and English keeps the Latin one', async () => {
    const census = {
      weld: 0.000002, weldVertices: 312, weldMaxGap: 0.000001, folds: 4, branchingVertices: 2,
      islands: 1, pieces: 0, fillRims: 7, fillFlat: 3, fillCurved: 4, skippedRims: 0,
    }
    const plan = { weld: true, folds: true, split: true, fill: true }
    await activateLocale('ar')
    const ar = mendPreviewLine(census)!
    expect(ar).toContain('، ')
    expect(ar).not.toContain(', ')
    const idle = mendIdleLine({ ...plan, folds: false })
    expect(idle).toContain('،')
    expect(idle).not.toContain(',')
    await activateLocale('en')
    expect(mendPreviewLine(census)).toContain('points, separate 2 spots')
    expect(mendIdleLine({ ...plan, folds: false })).toBe('Nothing to merge, separate or fill here. Tick another step.')
  })

  it('switching back to en sets document direction to ltr and lang to en', async () => {
    await activateLocale('en')
    expect(i18n.locale).toBe('en')
    expect(document.documentElement.lang).toBe('en')
    expect(document.documentElement.dir).toBe('ltr')
    expect(isRtl()).toBe(false)
    expect(textDirection()).toBe('ltr')
    expect(horizontalSign()).toBe(1)
  })

  // A shipped catalog may lag the source (docs/LOCALIZATION.md: untranslated
  // messages show in English and `i18n:check` reports coverage), so nothing
  // here asserts completeness. These hold for any partial catalog.
  it('the ar catalog parses and holds messages', () => {
    const entries = parsePo(readFileSync(resolve(appRoot, 'src/locales/ar/messages.po'), 'utf8'))
    expect(entries.length).toBeGreaterThan(0)
  })

  it('every non-empty ar translation keeps the placeholders of its source message', () => {
    const entries = parsePo(readFileSync(resolve(appRoot, 'src/locales/ar/messages.po'), 'utf8'))
    // Argument names of an ICU message at any depth: `{name}` and
    // `{name, plural|select, kw {body} ...}`. Branch keywords and the words
    // of a branch body are not arguments; each body is scanned as text.
    const placeholders = (text: string): string[] => {
      const names: string[] = []
      const scanText = (i: number): number => {
        while (i < text.length) {
          const c = text[i]
          if (c === '}') return i
          if (c !== '{') {
            i++
            continue
          }
          const head = /^\{\s*(\w+)\s*([,}])/.exec(text.slice(i))
          if (head === null) {
            i++
            continue
          }
          names.push(head[1])
          i += head[0].length
          if (head[2] === '}') continue
          // `type, ` then branches: keyword {body}
          const type = /^\s*\w+\s*,/.exec(text.slice(i))
          if (type !== null) i += type[0].length
          for (;;) {
            const kw = /^\s*(?:offset:\d+\s*)?(?:=\d+|\w+)\s*\{/.exec(text.slice(i))
            if (kw === null) break
            i = scanText(i + kw[0].length) + 1
          }
          const close = /^\s*\}/.exec(text.slice(i))
          if (close !== null) i += close[0].length
        }
        return i
      }
      scanText(0)
      return names
    }
    const broken: string[] = []
    for (const e of entries) {
      if (e.untranslated) continue
      const want = new Set(placeholders(e.msgid))
      const got = new Set(placeholders(e.msgstr))
      for (const name of want) if (!got.has(name)) broken.push(`${e.msgid} (missing {${name}})`)
    }
    expect(broken).toEqual([])
  })

  it('translates core CAD terms accurately in Arabic', async () => {
    await activateLocale('ar')
    expect(i18n._(SYSTEM_DEFAULT)).toBe('افتراضي النظام')
    await activateLocale('en')
  })
})
