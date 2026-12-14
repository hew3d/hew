/* oxlint-disable lingui/no-unlocalized-strings -- test fixtures: catalog text */
import { readFileSync } from 'node:fs'
import { dirname, resolve } from 'node:path'
import { fileURLToPath } from 'node:url'
import { render } from '@testing-library/react'
import { describe, expect, it, vi } from 'vitest'
import { ImportReportDialog } from './ImportReportDialog'
import type { ImportReport } from '../io/fileHost'

// An opened .skp Hew did not read whole says Hew won't save over the original.
// The sentence is PER SHELL. Shop Mode cannot "ask where to put this document",
// so it points at "Save a copy". The desktop app and the web app keep the
// sentence that was there before, unchanged in every catalog. The dialog is
// told it is in Shop by a boolean `shop` prop (the Shop host passes
// shop={true}; App.tsx passes nothing).

const { parsePo } = await import('../../scripts/po.mjs')
const root = resolve(dirname(fileURLToPath(import.meta.url)), '..')

function catalog(locale: string): Map<string, string> {
  const text = readFileSync(resolve(root, 'locales', locale, 'messages.po'), 'utf8')
  return new Map((parsePo(text) as Array<{ msgid: string; msgstr: string }>).map((e) => [e.msgid, e.msgstr]))
}

const EN = 'Hew won’t save over the original file. Use Save a copy to keep this document.'
const DE = 'Hew überschreibt die Originaldatei nicht. Verwenden Sie „Eine Kopie speichern“, um dieses Dokument zu behalten.'
const AR = 'لن يحفظ Hew فوق الملف الأصلي. استخدم «حفظ نسخة» للاحتفاظ بهذا المستند.'
const OLD = 'Hew won’t save over the original file. Save will ask where to put this document.'
// msgstrs exactly as at ed26d8b7 (the desktop and web wording, never retranslated).
const OLD_DE = 'Hew überschreibt die ursprüngliche Datei nicht. Beim Speichern fragt Hew, wohin dieses Dokument gespeichert werden soll.'
const OLD_AR = 'لن يحفظ Hew فوق الملف الأصلي. عند الحفظ سيسألك عن مكان حفظ هذا المستند.'

const health = {
  objects: 1, solids: 1, flat_sheets: 0, bent_sheets: 0, cappable: 0, holes: 0, mixed: 0, non_manifold: 0, seam_families: 0,
}
const incomplete = {
  objects_created: 1, lines_added: 0, watertight: 1, leaky: 0, health,
  skipped: [], textures_missing: [], warnings: [], incomplete: true,
} as ImportReport

const noteOf = () => document.querySelector('[data-import-incomplete]')

describe('the opened-and-incomplete notice, per shell', () => {
  it('Shop shows the Save a copy sentence and not the old one', () => {
    render(<ImportReportDialog report={incomplete} opened shop onClose={vi.fn()} />)
    expect(noteOf()).not.toBeNull()
    expect(noteOf()!.textContent).toContain(EN)
    expect(noteOf()!.textContent).not.toContain('Save will ask')
  })

  it('desktop and web (opened, not Shop) keep the old sentence', () => {
    render(<ImportReportDialog report={incomplete} opened onClose={vi.fn()} />)
    expect(noteOf()).not.toBeNull()
    expect(noteOf()!.textContent).toContain(OLD)
    expect(noteOf()!.textContent).not.toContain('Use Save a copy')
  })

  it.each([
    ['shop', true],
    ['not shop', false],
  ])('shows no save sentence for an import (not opened), %s', (_n, shop) => {
    render(<ImportReportDialog report={incomplete} shop={shop} onClose={vi.fn()} />)
    expect(noteOf()!.textContent).not.toContain('save over the original')
  })
})

describe('catalog: the Shop sentence', () => {
  it('is in en as its own source entry', () => {
    expect(catalog('en').get(EN)).toBe(EN)
  })
  it('is translated into German as ruled', () => {
    expect(catalog('de').get(EN)).toBe(DE)
  })
  it('is translated into Arabic as ruled', () => {
    expect(catalog('ar').get(EN)).toBe(AR)
  })
})

describe('catalog: the old desktop/web sentence is untouched (as at ed26d8b7)', () => {
  it('en keeps the msgid and msgstr', () => {
    expect(catalog('en').get(OLD)).toBe(OLD)
  })
  it('de keeps its original msgstr', () => {
    expect(catalog('de').get(OLD)).toBe(OLD_DE)
  })
  it('ar keeps its original msgstr', () => {
    expect(catalog('ar').get(OLD)).toBe(OLD_AR)
  })
})

// The label inside the sentence must be the catalog's own label for Shop's
// Save a copy command (src/shop/DocumentMenu.tsx: "Save a copy (.hew)", its
// file-type suffix aside).
describe('catalog: the label in the notice equals the Shop command label', () => {
  const COMMAND = 'Save a copy (.hew)'
  const label = (locale: string) => (catalog(locale).get(COMMAND) ?? '').replace(/\s*\(\.hew\)\s*$/, '')
  it.each([
    ['en', EN],
    ['de', DE],
    ['ar', AR],
  ])('%s: the notice contains the command label', (locale, sentence) => {
    const l = label(locale)
    expect(l, `${locale} command label exists`).not.toBe('')
    expect(sentence, `${locale} notice carries "${l}"`).toContain(l)
  })
})
