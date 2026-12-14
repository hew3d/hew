/**
 * The items the native shell never greys (D7, D18): on macOS the four
 * clipboard items keep their key equivalents so a focused text field gets
 * the key, and Edit > Select All needs the same. Off macOS the clipboard
 * items are gated like any other item, so that exemption is applied per
 * platform by App; this file pins the shared list.
 */
import { describe, expect, it } from 'vitest'
import { NATIVE_MENU_NEVER_GREYED } from './i18n/nativeMenuCommands'

describe('NATIVE_MENU_NEVER_GREYED (D18)', () => {
  it('holds Select All with the four clipboard items', () => {
    for (const id of ['edit-cut', 'edit-copy', 'edit-paste', 'edit-paste-in-place', 'edit-select-all']) {
      expect(NATIVE_MENU_NEVER_GREYED.has(id), `${id} must never be greyed`).toBe(true)
    }
  })

  it('does not hold Select None, which greys while busy (lead ruling)', () => {
    expect(NATIVE_MENU_NEVER_GREYED.has('edit-select-none')).toBe(false)
  })
})
