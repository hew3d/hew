/* oxlint-disable lingui/no-unlocalized-strings -- test fixtures */
import { describe, expect, it } from 'vitest'
import { itemFileName } from './fileNaming'

describe('library file names', () => {
  // Finding A-14: a long typed name makes the save's temp file name exceed 255 bytes.
  it('a very long item name still gives a file name that can be written', () => {
    const base = itemFileName('a'.repeat(300), '0f3a9c00-0000-4000-8000-000000000000', 'component').split('/')[1]
    // The writer appends `.<pid>-<nanos>.tmp` to the name before renaming.
    const temp = `${base}.4194304-1797000000000000000.tmp`
    expect(new TextEncoder().encode(temp).length).toBeLessThanOrEqual(255)
  })
})
