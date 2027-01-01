// @vitest-environment jsdom
/**
 * Keys that belong to the page (D26): Ctrl+F and Ctrl+E, and Esc stepping
 * back one level at a time.
 */
import { fireEvent, render, screen } from '@testing-library/react'
import { beforeEach, describe, expect, it, vi } from 'vitest'
import { chordFromEvent, chordToString } from '../../keymap/chord'
import { commandForChord, resetAllChords, setChords } from '../../keymap/keymap'
import { ConsentSheet } from '../../plugins/ConsentSheet'
import type { ConsentPayload } from '../../plugins/types'
import { control, goTo, must, navButton, pageDialog, press, renderPage } from './pageKit'

beforeEach(() => {
  localStorage.clear()
  resetAllChords()
  document.body.innerHTML = ''
})

const box = () => must<HTMLInputElement>('#settings-search')
const searching = () => document.querySelector('[data-settings-results]') !== null
const width = (px: number) =>
  Object.defineProperty(window, 'innerWidth', { configurable: true, writable: true, value: px })

describe('Ctrl+F and Ctrl+E', () => {
  it.each(['f', 'e'])('Ctrl+%s focuses search from anywhere on the page', (key) => {
    width(1280)
    renderPage()
    goTo('view')
    control('view-smooth-camera').focus()
    const ev = press(key, { ctrlKey: true, code: `Key${key.toUpperCase()}` })
    expect(box()).toHaveFocus()
    expect(ev.defaultPrevented).toBe(true)
  })
})

describe.each([
  ['a conflict message', { key: 's', code: 'KeyS', ctrlKey: true }],
  ['a refusal message', { key: 'Enter', code: 'Enter' }],
])('with %s open in a shortcut row', (_what, recorded) => {
  beforeEach(() => width(1280))

  function ask() {
    renderPage()
    goTo('shortcuts')
    fireEvent.click(must('[data-settings-category="draw"]'))
    fireEvent.click(must('button[aria-expanded]', must('[data-settings-command="tool-line"]')))
    fireEvent.click(must('[data-settings-add]'))
    press(recorded.key, recorded, document.body)
    expect(screen.getByRole('alert')).toBeInTheDocument()
  }

  it.each(['f', 'e'])('Ctrl+%s still focuses search', (key) => {
    ask()
    press(key, { ctrlKey: true, code: `Key${key.toUpperCase()}` }, document.activeElement!)
    expect(box()).toHaveFocus()
  })

  it.each([
    ['open-palette', '/', 'Slash'],
    ['open-palette', 'k', 'KeyK'],
    ['open-settings', ',', 'Comma'],
  ])('lets the %s shortcut (Ctrl+%s) on to the app', (command, key, code) => {
    ask()
    expect(commandForChord(chordToString(chordFromEvent(new KeyboardEvent('keydown', { key, code, ctrlKey: true }), false)!))).toBe(command)
    const reached = vi.fn()
    window.addEventListener('keydown', reached)
    press(key, { ctrlKey: true, code }, document.activeElement!)
    window.removeEventListener('keydown', reached)
    expect(reached).toHaveBeenCalledTimes(1)
  })

  it('keeps another command’s shortcut from the app', () => {
    ask()
    const reached = vi.fn()
    window.addEventListener('keydown', reached)
    press('z', { ctrlKey: true, code: 'KeyZ' }, document.activeElement!)
    window.removeEventListener('keydown', reached)
    expect(reached).not.toHaveBeenCalled()
  })
})

describe('the Esc ladder', () => {
  beforeEach(() => width(1280))

  it('closes Settings from a page', () => {
    const { onClose } = renderPage()
    press('Escape')
    expect(onClose).toHaveBeenCalledTimes(1)
  })

  it('stands down while text is composed', () => {
    const { onClose } = renderPage()
    press('Escape', { isComposing: true })
    expect(onClose).not.toHaveBeenCalled()
  })

  it('closes an open dropdown first', () => {
    const { onClose } = renderPage()
    goTo('units')
    const dropdown = control('units-format')
    if (dropdown instanceof HTMLSelectElement) return
    fireEvent.click(dropdown)
    expect(screen.getByRole('listbox')).toBeInTheDocument()
    press('Escape')
    expect(screen.queryByRole('listbox')).toBeNull()
    expect(onClose).not.toHaveBeenCalled()
    press('Escape')
    expect(onClose).toHaveBeenCalledTimes(1)
  })

  it('closes the Reset all flyout first', () => {
    const { onClose } = renderPage()
    goTo('shortcuts')
    fireEvent.click(must('[data-settings-category="draw"]'))
    fireEvent.click(must('button[aria-expanded]', must('[data-settings-command="tool-line"]')))
    fireEvent.click(must('[data-settings-add]'))
    press('j', { code: 'KeyJ', shiftKey: true }, document.body)
    fireEvent.click(must('[data-settings-breadcrumb] button'))
    fireEvent.click(must('[data-settings-reset-all]'))
    press('Escape')
    expect(document.querySelector('[data-settings-reset-all-confirm]')).toBeNull()
    expect(onClose).not.toHaveBeenCalled()
  })

  it('closes the Reset all flyout after focus has left it', () => {
    setChords('tool-line', [])
    const { onClose } = renderPage()
    goTo('shortcuts')
    fireEvent.click(must('[data-settings-reset-all]'))
    navButton('view')!.focus()
    press('Escape')
    expect(document.querySelector('[data-settings-reset-all-confirm]')).toBeNull()
    expect(onClose).not.toHaveBeenCalled()
  })

  it('closes the hamburger overlay first', () => {
    width(600)
    const { onClose } = renderPage()
    fireEvent.click(must('[data-settings-menu]'))
    press('Escape')
    expect(pageDialog()).not.toHaveAttribute('data-settings-nav-open')
    expect(onClose).not.toHaveBeenCalled()
  })

  it('dismisses a shortcut conflict, then clears the filter, then goes up, then closes', () => {
    const { onClose } = renderPage()
    goTo('shortcuts')
    fireEvent.click(must('[data-settings-category="draw"]'))
    fireEvent.click(must('button[aria-expanded]', must('[data-settings-command="tool-line"]')))
    fireEvent.click(must('[data-settings-add]'))
    press('s', { code: 'KeyS', ctrlKey: true }, document.body)
    expect(screen.getByRole('alert')).toBeInTheDocument()
    press('Escape')
    expect(screen.queryByRole('alert')).toBeNull()
    expect(document.querySelector('[data-settings-command="tool-line"]')).not.toBeNull()
    press('Escape')
    expect(document.querySelector('[data-settings-category="draw"]')).not.toBeNull()
    const filter = must<HTMLInputElement>('#settings-shortcut-filter')
    filter.focus()
    fireEvent.change(filter, { target: { value: 'line' } })
    press('Escape')
    expect(filter.value).toBe('')
    expect(onClose).not.toHaveBeenCalled()
    press('Escape')
    expect(onClose).toHaveBeenCalledTimes(1)
  })

  it('clears an active search before going up or closing', () => {
    const { onClose } = renderPage()
    goTo('shortcuts')
    fireEvent.click(must('[data-settings-category="draw"]'))
    fireEvent.change(box(), { target: { value: 'theme' } })
    press('Escape', {}, box())
    expect(box().value).toBe('')
    expect(searching()).toBe(false)
    expect(document.querySelector('[data-settings-command="tool-line"]')).not.toBeNull()
    press('Escape')
    expect(document.querySelector('[data-settings-category="draw"]')).not.toBeNull()
    expect(onClose).not.toHaveBeenCalled()
    expect(navButton('shortcuts')).toHaveAttribute('aria-current', 'page')
  })

  it('leaves Esc to a sheet drawn above the page', () => {
    const { onClose } = renderPage()
    const consent: ConsentPayload = {
      id: 'com.example.x', name: 'P', version: '1.0.0', permissions: [], optional: [], warnings: [],
      on_startup: false, activation_reason: null, signer: null, unsigned: true,
      source: { kind: 'file', name: 'p.hewplugin' }, replaces: null, update: null,
    }
    const cancel = { called: 0 }
    const sheet = render(<ConsentSheet consent={consent} onInstall={() => {}} onCancel={() => cancel.called++} />)
    press('Escape')
    expect(cancel.called).toBe(1)
    expect(onClose).not.toHaveBeenCalled()
    sheet.unmount()
    press('Escape')
    expect(onClose).toHaveBeenCalledTimes(1)
  })

  it('takes Esc from a window hidden behind the page, which does not receive it', () => {
    const hidden = document.createElement('div')
    hidden.setAttribute('role', 'dialog')
    hidden.setAttribute('aria-modal', 'false')
    document.body.appendChild(hidden)
    let heard = 0
    hidden.addEventListener('keydown', () => heard++)
    const { onClose } = renderPage()
    press('Escape')
    expect(onClose).toHaveBeenCalledTimes(1)
    expect(heard).toBe(0)
    hidden.remove()
  })
})
