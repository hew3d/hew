/**
 * Keyboard shortcuts in the Mac's Settings window: the shared `ShortcutsBlock`
 * with the window's own category state (M11), back control and Escape (M12),
 * focus (M13), list keys (M14) and Reset all (M17). It also pins, on the
 * block, what the Mac's flat list used to pin.
 */
import { i18n } from '@lingui/core'
import { act, fireEvent, screen, within } from '@testing-library/react'
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest'
import { chordsFor, commandForChord, isRecordingChord, overrides, resetAllChords, setChords } from '../keymap/keymap'
import { renderTab } from './macKit'
import { all, must, press } from './page/pageKit'
import { SHORTCUT_CATEGORIES, categoryOf, type ShortcutCategoryId } from './shortcutCategories'

const closed = vi.hoisted(() => vi.fn())
vi.mock('@tauri-apps/api/webviewWindow', () => ({
  getCurrentWebviewWindow: () => ({ listen: async () => () => {}, close: closed }),
}))

beforeEach(() => {
  localStorage.clear()
  resetAllChords()
  closed.mockClear()
})
afterEach(() => {
  document.body.innerHTML = ''
})

const panel = () => screen.getByRole('tabpanel')
const show = () => renderTab('Keyboard shortcuts')
const categoryCard = (id: ShortcutCategoryId) => must(`[data-settings-category="${id}"]`)
const openCategory = (id: ShortcutCategoryId) => fireEvent.click(categoryCard(id))
const row = (id: string) => must(`[data-settings-command="${id}"]`)
const head = (id: string) => must('button[aria-expanded]', row(id))
const openRow = (id: string) => fireEvent.click(head(id))
const heads = () => all('.hws-cmdhead')
const filter = () => must<HTMLInputElement>('#settings-shortcut-filter')
const back = () => screen.queryByRole('button', { name: 'Back' })
const categoryName = (id: ShortcutCategoryId) => i18n._(SHORTCUT_CATEGORIES.find((c) => c.id === id)!.label)

/** Shows `id`'s row, open, on its category's sub-page. */
function at(id: string): ShortcutCategoryId {
  show()
  const category = categoryOf(id)!
  openCategory(category)
  openRow(id)
  return category
}
const listen = (id: string) => fireEvent.click(must('[data-settings-add]', row(id)))
function key(init: KeyboardEventInit & { key: string }, target: Element = document.body): KeyboardEvent {
  return press(init.key, init, target)
}
const escape = () => press('Escape', { code: 'Escape' })

describe('categories', () => {
  it('shows one card per category, with its icon, and no commands at the top', () => {
    show()
    expect(all('[data-settings-category]')).toHaveLength(9)
    expect(categoryCard('draw').querySelector('.hws-rowicon')).not.toBeNull()
    expect(all('[data-settings-command]')).toHaveLength(0)
    expect(back()).toBeNull()
  })

  it('opens a category with a Back button and its name as the heading, in a fresh pane', () => {
    show()
    const top = panel()
    openCategory('draw')
    expect(panel()).not.toBe(top)
    expect(back()).toBeInTheDocument()
    expect(panel()).toContainElement(back()!)
    expect(screen.getByRole('heading', { name: categoryName('draw') })).toBeInTheDocument()
    expect(heads().length).toBeGreaterThan(0)
    expect(document.querySelector('#settings-shortcut-filter')).toBeNull()
  })

  it('is cleared when the tab changes (M11)', () => {
    show()
    openCategory('draw')
    fireEvent.click(screen.getByRole('tab', { name: 'Units' }))
    expect(back()).toBeNull()
    fireEvent.click(screen.getByRole('tab', { name: 'Keyboard shortcuts' }))
    expect(categoryCard('draw')).toBeInTheDocument()
    expect(back()).toBeNull()
  })
})

describe('focus (M13)', () => {
  it('goes to the first command row on opening, and to the category’s card on Back', () => {
    show()
    openCategory('modify')
    expect(document.activeElement).toBe(heads()[0])
    fireEvent.click(back()!)
    expect(document.activeElement).toBe(categoryCard('modify'))
  })

  it('goes to the category’s card on Escape', () => {
    show()
    openCategory('camera')
    escape()
    expect(document.activeElement).toBe(categoryCard('camera'))
  })
})

describe('Escape (M12)', () => {
  it('leaves an open category', () => {
    show()
    openCategory('draw')
    escape()
    expect(back()).toBeNull()
    expect(categoryCard('draw')).toBeInTheDocument()
    expect(closed).not.toHaveBeenCalled()
  })

  it('leaves the category with a command row expanded', () => {
    at('tool-line')
    head('tool-line').focus()
    escape()
    expect(back()).toBeNull()
  })

  it('cancels only a recording', () => {
    at('tool-line')
    listen('tool-line')
    expect(isRecordingChord()).toBe(true)
    escape()
    expect(isRecordingChord()).toBe(false)
    expect(back()).toBeInTheDocument()
    expect(row('tool-line')).toBeInTheDocument()
    escape()
    expect(back()).toBeNull()
  })

  it('cancels only a conflict question', () => {
    at('tool-dimension')
    listen('tool-dimension')
    key({ key: 'o', code: 'KeyO' })
    escape()
    expect(within(row('tool-dimension')).queryByRole('button', { name: 'Reassign' })).toBeNull()
    expect(back()).toBeInTheDocument()
  })

  it('leaves Escape to a dialog over the pane', () => {
    show()
    openCategory('draw')
    const dialog = document.createElement('div')
    dialog.setAttribute('role', 'dialog')
    document.body.appendChild(dialog)
    escape()
    expect(back()).toBeInTheDocument()
    dialog.remove()
    escape()
    expect(back()).toBeNull()
  })

  it('at the top level closes only the Reset-all flyout', () => {
    setChords('tool-line', ['Shift+J'])
    show()
    fireEvent.click(must('[data-settings-reset-all]'))
    expect(screen.getByRole('dialog', { name: 'Reset all shortcuts?' })).toBeInTheDocument()
    escape()
    expect(screen.queryByRole('dialog')).toBeNull()
    expect(document.activeElement).toBe(must('[data-settings-reset-all]'))
    expect(chordsFor('tool-line')).toEqual(['Shift+J'])
    expect(categoryCard('draw')).toBeInTheDocument()
    expect(closed).not.toHaveBeenCalled()
  })

  it('at the top level clears a focused filter, and otherwise does nothing', () => {
    show()
    fireEvent.change(filter(), { target: { value: 'extrude' } })
    openRow('tool-pushpull')
    head('tool-pushpull').focus()
    escape()
    expect(filter().value).toBe('extrude')
    expect(head('tool-pushpull')).toHaveAttribute('aria-expanded', 'true')
    act(() => filter().focus())
    escape()
    expect(filter().value).toBe('')
    escape()
    expect(categoryCard('draw')).toBeInTheDocument()
    expect(screen.getByRole('tab', { name: 'Keyboard shortcuts' })).toHaveAttribute('aria-selected', 'true')
    expect(closed).not.toHaveBeenCalled()
  })
})

describe('list keys (M14)', () => {
  const stops = (items: HTMLElement[]) => items.filter((el) => el.tabIndex === 0)
  const down = () => press('ArrowDown')

  it('makes the category cards one Tab stop, moved by the arrows, Home and End', () => {
    show()
    const cards = all('[data-settings-category]')
    expect(stops(cards)).toEqual([cards[0]])
    act(() => cards[0].focus())
    down()
    expect(document.activeElement).toBe(cards[1])
    press('End')
    expect(document.activeElement).toBe(cards.at(-1))
    press('Home')
    expect(document.activeElement).toBe(cards[0])
    expect(stops(cards)).toEqual([cards[0]])
  })

  it('makes the command rows one Tab stop; Right and Left open and close a row', () => {
    show()
    openCategory('draw')
    expect(stops(heads())).toEqual([heads()[0]])
    down()
    expect(document.activeElement).toBe(heads()[1])
    expect(stops(heads())).toEqual([heads()[1]])
    press('ArrowUp')
    expect(document.activeElement).toBe(heads()[0])
    press('ArrowRight')
    expect(heads()[0]).toHaveAttribute('aria-expanded', 'true')
    press('ArrowLeft')
    expect(heads()[0]).toHaveAttribute('aria-expanded', 'false')
  })

  it('goes from the filter to the first result and back', () => {
    show()
    fireEvent.change(filter(), { target: { value: 'line' } })
    act(() => filter().focus())
    down()
    expect(document.activeElement).toBe(heads()[0])
    press('ArrowUp')
    expect(document.activeElement).toBe(filter())
  })

  it('leaves Tab, F6, paging and the search chords to the system', () => {
    show()
    openCategory('draw')
    for (const [name, init] of [
      ['Tab', {}],
      ['F6', {}],
      ['PageDown', {}],
      ['f', { code: 'KeyF', metaKey: true }],
      ['e', { code: 'KeyE', ctrlKey: true }],
      ['ArrowLeft', { altKey: true }],
    ] as const) {
      expect(press(name, init, heads()[0]).defaultPrevented, name).toBe(false)
    }
    expect(back()).toBeInTheDocument()
  })
})

describe('Reset all (M17)', () => {
  it('is disabled with nothing changed, and only at the top level', () => {
    show()
    expect(must('[data-settings-reset-all]')).toBeDisabled()
    openCategory('draw')
    expect(document.querySelector('[data-settings-reset-all]')).toBeNull()
  })

  it('asks first, and resets only once confirmed', () => {
    setChords('tool-orbit', ['Ctrl+H'])
    show()
    fireEvent.click(must('[data-settings-reset-all]'))
    fireEvent.click(within(screen.getByRole('dialog')).getByRole('button', { name: 'Cancel' }))
    expect(chordsFor('tool-orbit')).toEqual(['Ctrl+H'])
    fireEvent.click(must('[data-settings-reset-all]'))
    fireEvent.click(must('[data-settings-reset-all-confirm]'))
    expect(overrides()).toEqual({})
    expect(must('[data-settings-reset-all]')).toBeDisabled()
  })
})

// What `ControlsPane` pinned, now on the block the window mounts.
describe('recording a shortcut', () => {
  it('lists keys, and finds commands the palette does not list and by synonym', () => {
    show()
    fireEvent.change(filter(), { target: { value: 'Rectangle' } })
    expect(within(row('tool-rectangle')).getByText('R')).toBeInTheDocument()
    expect(within(row('tool-rectangle')).getByText('2')).toBeInTheDocument()
    for (const [query, command] of [['Command Palette', 'open-palette'], ['Zoom Extents', 'zoom-extents'], ['extrude', 'tool-pushpull']]) {
      fireEvent.change(filter(), { target: { value: query } })
      expect(document.querySelector(`[data-settings-command="${command}"]`), command).not.toBeNull()
    }
    expect(document.querySelector('[data-settings-command="tool-rectangle"]')).toBeNull()
  })

  it('records a new key, waiting past a modifier alone, and marks the command changed', () => {
    at('tool-dimension')
    listen('tool-dimension')
    expect(within(row('tool-dimension')).getByText('Press a key…')).toBeInTheDocument()
    key({ key: 'Shift', code: 'ShiftLeft', shiftKey: true })
    expect(isRecordingChord()).toBe(true)
    key({ key: 'd', code: 'KeyD' })
    expect(chordsFor('tool-dimension')).toEqual(['D'])
    expect(within(row('tool-dimension')).getAllByText('D').length).toBeGreaterThan(0)
    expect(within(row('tool-dimension')).getByLabelText('Changed from the default')).toBeInTheDocument()
    expect(isRecordingChord()).toBe(false)
  })

  it('keeps the recorded key away from every other listener', () => {
    let reached = false
    const spy = () => {
      reached = true
    }
    at('tool-dimension')
    listen('tool-dimension')
    window.addEventListener('keydown', spy)
    key({ key: 'd', code: 'KeyD' })
    window.removeEventListener('keydown', spy)
    expect(reached).toBe(false)
  })

  it('leaves typing in the filter alone while listening', () => {
    show()
    fireEvent.change(filter(), { target: { value: 'Dimension' } })
    openRow('tool-dimension')
    listen('tool-dimension')
    const event = key({ key: 'q', code: 'KeyQ' }, filter())
    expect(event.defaultPrevented).toBe(false)
    expect(chordsFor('tool-dimension')).toEqual([])
  })

  it('cancels on Esc', () => {
    at('tool-dimension')
    listen('tool-dimension')
    escape()
    expect(chordsFor('tool-dimension')).toEqual([])
    expect(within(row('tool-dimension')).queryByText('Press a key…')).toBeNull()
  })

  it('asks before taking a key another command uses, and Reassign moves it', () => {
    at('tool-dimension')
    listen('tool-dimension')
    key({ key: 'o', code: 'KeyO' })
    expect(within(row('tool-dimension')).getByText('O is used by Orbit.')).toBeInTheDocument()
    expect(commandForChord('O')).toBe('tool-orbit')
    fireEvent.click(within(row('tool-dimension')).getByRole('button', { name: 'Reassign' }))
    expect(commandForChord('O')).toBe('tool-dimension')
    expect(chordsFor('tool-orbit')).toEqual([])
  })

  it('changes nothing on Cancel at a conflict', () => {
    at('tool-dimension')
    listen('tool-dimension')
    key({ key: 'o', code: 'KeyO' })
    fireEvent.click(within(row('tool-dimension')).getByRole('button', { name: 'Cancel' }))
    expect(commandForChord('O')).toBe('tool-orbit')
    expect(overrides()).toEqual({})
  })

  it('refuses the tools’ gesture keys', () => {
    at('tool-dimension')
    listen('tool-dimension')
    key({ key: 'ArrowUp', code: 'ArrowUp' })
    expect(within(row('tool-dimension')).getByText('↑ belongs to the tools and can’t be a shortcut.')).toBeInTheDocument()
    expect(chordsFor('tool-dimension')).toEqual([])
  })

  it('removes a key from an open row, and resets one command', () => {
    show()
    openCategory('draw')
    expect(within(row('tool-rectangle')).queryByRole('button', { name: 'Remove 2 from Rectangle' })).toBeNull()
    openRow('tool-rectangle')
    fireEvent.click(within(row('tool-rectangle')).getByRole('button', { name: 'Remove 2 from Rectangle' }))
    expect(chordsFor('tool-rectangle')).toEqual(['R'])
    fireEvent.click(within(row('tool-rectangle')).getByRole('button', { name: 'Reset' }))
    expect(chordsFor('tool-rectangle')).toEqual(['R', '2'])
  })

  it('keeps keys from the app at a conflict but leaves the buttons their default action', () => {
    let reached = 0
    const spy = () => {
      reached++
    }
    at('tool-dimension')
    listen('tool-dimension')
    key({ key: 'o', code: 'KeyO' })
    const reassign = within(row('tool-dimension')).getByRole('button', { name: 'Reassign' })
    window.addEventListener('keydown', spy)
    for (const name of [' ', 'Enter', 'Tab', 'Delete', 'z']) {
      const event = key({ key: name, code: name === ' ' ? 'Space' : name }, reassign)
      expect(event.defaultPrevented, name).toBe(false)
    }
    window.removeEventListener('keydown', spy)
    expect(reached).toBe(0)
    expect(commandForChord('O')).toBe('tool-orbit')
    fireEvent.click(reassign)
    expect(commandForChord('O')).toBe('tool-dimension')
  })

  it('Esc at a conflict reaches nothing else', () => {
    let reached = false
    const spy = () => {
      reached = true
    }
    at('tool-dimension')
    listen('tool-dimension')
    key({ key: 'o', code: 'KeyO' })
    window.addEventListener('keydown', spy)
    escape()
    window.removeEventListener('keydown', spy)
    expect(reached).toBe(false)
    expect(commandForChord('O')).toBe('tool-orbit')
    expect(isRecordingChord()).toBe(false)
  })

  it('swallows keys at a refusal the same way', () => {
    let reached = false
    const spy = () => {
      reached = true
    }
    at('tool-dimension')
    listen('tool-dimension')
    window.addEventListener('keydown', spy)
    key({ key: 'ArrowUp', code: 'ArrowUp' })
    key({ key: 'Delete', code: 'Delete' })
    window.removeEventListener('keydown', spy)
    expect(reached).toBe(false)
    expect(within(row('tool-dimension')).getByRole('button', { name: 'Try Another' })).toBeInTheDocument()
  })
})
