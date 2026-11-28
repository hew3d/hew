import { describe, expect, it } from 'vitest'
import { isHeldModifierKey } from './heldModifierKey'

describe('isHeldModifierKey', () => {
  it.each(['Control', 'Alt', 'Meta'])('treats %s as a held modifier', (key) => {
    expect(isHeldModifierKey(key)).toBe(true)
  })

  it.each(['a', 'Enter', 'Escape', 'Shift', 'ArrowUp', 'Tab', ''])('does not treat %j as a held modifier', (key) => {
    expect(isHeldModifierKey(key)).toBe(false)
  })
})
