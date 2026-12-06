import { describe, expect, it } from 'vitest'
import { importReportLogNotes } from './importReportLog'

const clean = { warnings: [], incomplete: undefined, textures_missing: [], skipped: [] }

describe('importReportLogNotes', () => {
  it('says nothing for a clean report', () => {
    expect(importReportLogNotes(clean)).toEqual([])
    expect(importReportLogNotes({ ...clean, incomplete: false })).toEqual([])
  })

  it('notes a partial read, warnings, missing textures and skipped items', () => {
    const notes = importReportLogNotes({
      incomplete: true,
      warnings: ['reader skipped a record it could not decode (materials/Layer_Layer0/material.xml, 44 bytes at 0x1058)'],
      textures_missing: ['wood.jpg', 'brick.png'],
      skipped: [{ name: 'Door', reason: 'not a solid' }],
    })
    expect(notes).toEqual([
      'File not taken in whole (read only in part, or not at all); parts of the model may be missing',
      'Reader warnings (1): reader skipped a record it could not decode (materials/Layer_Layer0/material.xml, 44 bytes at 0x1058)',
      'Textures missing (2): wood.jpg | brick.png',
      'Skipped (1): Door: not a solid',
    ])
  })

  it('caps the entries and cuts long ones short', () => {
    const many = Array.from({ length: 12 }, (_, i) => `w${i}`)
    const [line] = importReportLogNotes({ ...clean, warnings: many })
    expect(line).toBe('Reader warnings (12): w0 | w1 | w2 | w3 | w4 | w5 | w6 | w7 (+4 more)')
    const [long] = importReportLogNotes({ ...clean, warnings: ['x'.repeat(500)] })
    expect(long).toBe(`Reader warnings (1): ${'x'.repeat(200)}…`)
    // A cut falls between code points, never inside a surrogate pair.
    const [emoji] = importReportLogNotes({ ...clean, warnings: ['😀'.repeat(300)] })
    expect(emoji).toBe(`Reader warnings (1): ${'😀'.repeat(200)}…`)
  })
})
