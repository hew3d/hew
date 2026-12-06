import { describe, expect, it } from 'vitest'
import { effectsNoticeText, effectsPreviewText } from './effectsText'

const none = { removed: [], converted: [], ownConverted: false }

describe('effectsPreviewText', () => {
  it('says nothing when nothing is removed or converted', () => {
    expect(effectsPreviewText(none)).toBeNull()
  })
  it('removed, singular and plural', () => {
    expect(effectsPreviewText({ ...none, removed: [1] })).toBe('Also removes 1 fillet beside it')
    expect(effectsPreviewText({ ...none, removed: [1, 2] })).toBe('Also removes 2 fillets beside it')
    expect(effectsPreviewText({ ...none, removed: [4, 5, 6] })).toBe('Also removes 3 fillets beside it')
  })
  it('converted neighbors, singular and plural', () => {
    expect(effectsPreviewText({ ...none, converted: [2] })).toBe('1 fillet beside it becomes plain geometry')
    expect(effectsPreviewText({ ...none, converted: [2, 3] })).toBe(
      '2 fillets beside it become plain geometry',
    )
  })
  it('own blend converted', () => {
    expect(effectsPreviewText({ ...none, ownConverted: true })).toBe(
      'This fillet becomes plain geometry at this size',
    )
  })
  it('several effects at once: every sentence appears, one per line', () => {
    const text = effectsPreviewText({ removed: [1], converted: [2, 3], ownConverted: true })
    expect(text).not.toBeNull()
    const lines = text!.split('\n')
    expect(lines).toContain('This fillet becomes plain geometry at this size')
    expect(lines).toContain('Also removes 1 fillet beside it')
    expect(lines).toContain('2 fillets beside it become plain geometry')
  })
})

describe('effectsNoticeText', () => {
  it('says nothing when nothing is removed or converted', () => {
    expect(effectsNoticeText(none)).toBeNull()
  })
  it('removed, singular and plural', () => {
    expect(effectsNoticeText({ ...none, removed: [1] })).toBe(
      'Removed 1 fillet that no longer fits. Undo brings it back.',
    )
    expect(effectsNoticeText({ ...none, removed: [1, 2] })).toBe(
      'Removed 2 fillets that no longer fit. Undo brings them back.',
    )
  })
  it('converted neighbors, singular and plural', () => {
    expect(effectsNoticeText({ ...none, converted: [3] })).toBe(
      "1 fillet is now plain geometry and can't be edited as a fillet. Undo brings it back.",
    )
    expect(effectsNoticeText({ ...none, converted: [3, 4] })).toBe(
      "2 fillets are now plain geometry and can't be edited as fillets. Undo brings them back.",
    )
  })
  it('own blend converted', () => {
    expect(effectsNoticeText({ ...none, ownConverted: true })).toBe(
      "This fillet is now plain geometry and can't be resized again. Undo brings it back.",
    )
  })
  it('several effects at once: every sentence appears, one per line', () => {
    const text = effectsNoticeText({ removed: [1], converted: [2], ownConverted: true })
    expect(text).not.toBeNull()
    const lines = text!.split('\n')
    expect(lines).toContain("This fillet is now plain geometry and can't be resized again. Undo brings it back.")
    expect(lines).toContain('Removed 1 fillet that no longer fits. Undo brings it back.')
    expect(lines).toContain("1 fillet is now plain geometry and can't be edited as a fillet. Undo brings it back.")
  })
})
