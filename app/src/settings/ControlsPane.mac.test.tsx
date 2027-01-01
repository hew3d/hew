import { screen, fireEvent, within, act } from '@testing-library/react'
import { beforeEach, describe, expect, it, vi } from 'vitest'

// The macOS desktop: the native Edit items carry fixed accelerators.
vi.mock('../platform', async (orig) => ({ ...(await orig<typeof import('../platform')>()), isMac: true }))
vi.mock('../io/fileHost', async (orig) => ({ ...(await orig<typeof import('../io/fileHost')>()), isTauri: true }))

import { renderTab } from './macKit'
import { categoryOf } from './shortcutCategories'
import { chordsFor, commandForChord, resetAllChords, setChords } from '../keymap/keymap'

beforeEach(() => resetAllChords())

/** The command's row, on the Keyboard shortcuts tab's sub-page of its category. */
const row = (id: string): HTMLElement => document.querySelector<HTMLElement>(`[data-settings-command="${id}"]`)!

function show(id: string): void {
  renderTab('Keyboard shortcuts')
  fireEvent.click(document.querySelector(`[data-settings-category="${categoryOf(id)}"]`)!)
  fireEvent.click(row(id).querySelector('button[aria-expanded]')!)
}

function press(init: KeyboardEventInit): void {
  act(() => {
    window.dispatchEvent(new KeyboardEvent('keydown', { bubbles: true, cancelable: true, ...init }))
  })
}

function listen(id: string, name: string): void {
  fireEvent.click(within(row(id)).getByRole('button', { name: `Add a shortcut to ${name}` }))
}

describe('Keyboard shortcuts on the macOS desktop', () => {
  it('refuses a pinned native Edit chord for another command', () => {
    show('tool-dimension')
    listen('tool-dimension', 'Dimension')
    press({ key: 'z', code: 'KeyZ', metaKey: true })
    expect(within(row('tool-dimension')).getByText('⌘Z stays with Undo on this Mac and can’t be a shortcut.')).toBeInTheDocument()
    expect(chordsFor('tool-dimension')).toEqual([])
    expect(commandForChord('Meta+Z')).toBe('undo')
  })

  it('refuses a pinned Shift chord too', () => {
    show('tool-dimension')
    listen('tool-dimension', 'Dimension')
    press({ key: 'a', code: 'KeyA', metaKey: true, shiftKey: true })
    expect(within(row('tool-dimension')).getByText('⇧⌘A stays with Select None on this Mac and can’t be a shortcut.')).toBeInTheDocument()
  })

  it('refuses Cmd+Q, Cmd+H and Cmd+M as macOS system chords', () => {
    show('tool-dimension')
    for (const [key, code] of [['q', 'KeyQ'], ['h', 'KeyH'], ['m', 'KeyM']]) {
      listen('tool-dimension', 'Dimension')
      press({ key, code, metaKey: true })
      expect(
        within(row('tool-dimension')).getByText(`⌘${key.toUpperCase()} is reserved by macOS and can’t be a shortcut.`),
      ).toBeInTheDocument()
      press({ key: 'Escape', code: 'Escape' })
    }
    expect(chordsFor('tool-dimension')).toEqual([])
  })

  it('does not offer to remove the pinned chord, but removes the extras and keeps Reset', () => {
    show('undo')
    expect(within(row('undo')).queryByRole('button', { name: 'Remove ⌘Z from Undo' })).toBeNull()
    expect(within(row('undo')).getAllByText('⌘Z').length).toBeGreaterThan(0)

    act(() => setChords('undo', ['Meta+Z', 'Meta+Shift+U']))
    fireEvent.click(within(row('undo')).getByRole('button', { name: 'Remove ⇧⌘U from Undo' }))
    expect(chordsFor('undo')).toEqual(['Meta+Z'])

    act(() => setChords('undo', ['Meta+Z', 'Meta+Shift+U']))
    fireEvent.click(within(row('undo')).getByRole('button', { name: 'Reset' }))
    expect(chordsFor('undo')).toEqual(['Meta+Z'])
  })

  it('still allows an unpinned Cmd chord', () => {
    show('tool-dimension')
    listen('tool-dimension', 'Dimension')
    press({ key: 'u', code: 'KeyU', metaKey: true })
    expect(chordsFor('tool-dimension')).toEqual(['Meta+U'])
  })
})
