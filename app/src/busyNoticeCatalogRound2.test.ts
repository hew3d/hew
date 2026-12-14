/**
 * The Japanese catalog translates the busy notice's title (D20). The title
 * is the one msgid that names a plugin command; an empty msgstr would show
 * English to a Japanese reader while the rest of the strip is translated.
 */
import { readFileSync } from 'node:fs'
import { dirname, resolve } from 'node:path'
import { fileURLToPath } from 'node:url'
import { describe, expect, it } from 'vitest'

const PO = resolve(dirname(fileURLToPath(import.meta.url)), './locales/ja/messages.po')

describe('ja catalog: busy notice title (D20)', () => {
  it('has a non-empty msgstr for "{name} is working…"', () => {
    const po = readFileSync(PO, 'utf8')
    const entry = /^msgid "\{name\} is working…"\r?\nmsgstr "([^"]*)"/m.exec(po)
    expect(entry, 'the catalog has no entry for the busy notice title').not.toBeNull()
    expect((entry as RegExpExecArray)[1].trim()).not.toBe('')
  })
})
