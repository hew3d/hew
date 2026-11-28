import { readFileSync } from 'node:fs'
import { dirname, resolve } from 'node:path'
import { fileURLToPath } from 'node:url'
import { describe, expect, it } from 'vitest'
import { formatVersionOf, raiseFormatVersion, readStoredZip } from './raiseFormatVersion'

const fixture = new Uint8Array(
  readFileSync(resolve(dirname(fileURLToPath(import.meta.url)), '../fixtures/viewer-parts.hew')),
)

describe('raiseFormatVersion', () => {
  it('raises the manifest version by one and leaves every other byte alone', () => {
    const raised = raiseFormatVersion(fixture)
    expect(formatVersionOf(raised)).toBe(formatVersionOf(fixture) + 1)
    const before = readStoredZip(fixture)
    const after = readStoredZip(raised)
    expect(after.map(([name]) => name)).toEqual(before.map(([name]) => name))
    for (const [i, [name, data]] of after.entries()) {
      if (name !== 'manifest.json') expect(data).toEqual(before[i][1])
    }
    const text = (entries: [string, Uint8Array][]): string =>
      new TextDecoder().decode(entries.find(([name]) => name === 'manifest.json')![1])
    expect(text(after)).toBe(
      text(before).replace(`"format_version": ${formatVersionOf(fixture)}`, `"format_version": ${formatVersionOf(fixture) + 1}`),
    )
  })
})
