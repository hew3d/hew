/* oxlint-disable lingui/no-unlocalized-strings -- test data: the catalog keys. */
// The plugin screens' shared labels have a translation in every catalog that
// ships one. "Refresh" and "Retry" are on Get plugins and the Plugins side;
// an empty msgstr shows the English on those screens.

import { readFileSync } from 'node:fs'
import { dirname, join, resolve } from 'node:path'
import { fileURLToPath } from 'node:url'
import { beforeEach, describe, expect, it } from 'vitest'
import { requiresPreview } from '../test/requiresPreview'

// The .po reader is a plain Node script module shared by the i18n scripts.
const { parsePo } = await import('../../scripts/po.mjs')

beforeEach((ctx) => requiresPreview(ctx, 'plugins'))

const HERE = dirname(fileURLToPath(import.meta.url))
const LOCALES = resolve(HERE, '../locales')
const LABELS = ['Refresh', 'Retry']

describe('plugin screen labels are translated (de, ar, ru)', () => {
  it.each(['de', 'ar', 'ru'])('%s has a translation for every label', (locale) => {
    const entries = parsePo(readFileSync(join(LOCALES, locale, 'messages.po'), 'utf8'))
    for (const label of LABELS) {
      const found = entries.filter((e) => e.msgid === label && e.msgctxt === '')
      expect(found.length, `${locale}: "${label}" is in the catalog`).toBeGreaterThan(0)
      for (const entry of found) {
        expect(entry.msgstr, `${locale}: "${label}" msgstr`).not.toBe('')
      }
    }
  })
})
