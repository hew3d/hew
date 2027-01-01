import { describe, it, expect, afterEach } from 'vitest'
import { childPopupOpen } from './settingsEscape'

afterEach(() => {
  document.body.innerHTML = ''
})

describe('childPopupOpen', () => {
  it('is false with only the settings dialog open', () => {
    document.body.innerHTML = '<div role="dialog" id="s"></div>'
    expect(childPopupOpen(document.getElementById('s'))).toBe(false)
  })

  it('is true when a child dialog, menu or listbox is open, even portaled outside Settings', () => {
    for (const role of ['dialog', 'alertdialog', 'menu', 'listbox']) {
      document.body.innerHTML = `<div role="dialog" id="s"></div><div role="${role}"></div>`
      expect(childPopupOpen(document.getElementById('s'))).toBe(true)
    }
  })

  it('is true while a part of Settings is marked as owning Escape', () => {
    document.body.innerHTML = '<div role="dialog" id="s"><div data-settings-escape-child=""></div></div>'
    expect(childPopupOpen(document.getElementById('s'))).toBe(true)
  })

  it('ignores a window that does not own the keyboard (D26)', () => {
    document.body.innerHTML = '<div role="dialog" id="s"></div><div role="dialog" aria-modal="false"></div>'
    expect(childPopupOpen(document.getElementById('s'))).toBe(false)
  })
})
