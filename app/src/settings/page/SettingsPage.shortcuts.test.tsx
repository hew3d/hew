// @vitest-environment jsdom
/**
 * The Keyboard shortcuts page and its category sub-pages (D33 to D35).
 */
import { i18n } from '@lingui/core'
import { fireEvent, screen, within } from '@testing-library/react'
import { beforeEach, describe, expect, it } from 'vitest'
import { chordsFor, commandForChord, resetAllChords, setChords, isRecordingChord } from '../../keymap/keymap'
import { formatChordString } from '../../keymap/chord'
import { CATEGORY_COMMANDS, SHORTCUT_CATEGORIES, type ShortcutCategoryId } from '../shortcutCategories'
import { listedCommands } from '../shortcuts'
import { all, goTo, must, press, renderPage } from './pageKit'

beforeEach(() => {
  localStorage.clear()
  resetAllChords()
})

const listed = () => listedCommands((d) => i18n._(d))
const countOf = (category: ShortcutCategoryId) =>
  listed().filter((c) => CATEGORY_COMMANDS[category].includes(c.id)).length
const categoryCard = (id: ShortcutCategoryId) => must(`[data-settings-category="${id}"]`)
const row = (id: string) => must(`[data-settings-command="${id}"]`)
const openRow = (id: string) => fireEvent.click(must('button[aria-expanded]', row(id)))
const chip = (chord: string) => formatChordString(chord, false)

function shortcuts() {
  const view = renderPage()
  goTo('shortcuts')
  return view
}

function openCategory(id: ShortcutCategoryId) {
  fireEvent.click(categoryCard(id))
}

function record(id: string, init: KeyboardEventInit & { key: string }) {
  fireEvent.click(must('[data-settings-add]', row(id)))
  expect(isRecordingChord()).toBe(true)
  press(init.key, init, document.body)
}

describe('the top level', () => {
  it('shows one card per category, in order, with its count', () => {
    shortcuts()
    const shown = SHORTCUT_CATEGORIES.filter((c) => countOf(c.id) > 0).map((c) => c.id)
    expect(all('[data-settings-category]').map((e) => e.getAttribute('data-settings-category'))).toEqual(shown)
    for (const id of shown) {
      expect(categoryCard(id)).toHaveAttribute('data-settings-count', String(countOf(id)))
      expect(categoryCard(id).textContent).toContain(String(countOf(id)))
      expect(categoryCard(id)).not.toHaveAttribute('data-settings-changed')
    }
  })

  it('counts the customized commands of a category', () => {
    setChords('tool-line', ['Shift+J'])
    shortcuts()
    expect(categoryCard('draw')).toHaveAttribute('data-settings-changed', '1')
    expect(categoryCard('modify')).not.toHaveAttribute('data-settings-changed')
  })

  it('lists matching commands flat across categories, matching synonyms and shortcuts', () => {
    shortcuts()
    const filter = must<HTMLInputElement>('#settings-shortcut-filter')
    fireEvent.change(filter, { target: { value: 'extrude' } })
    expect(row('tool-pushpull')).toBeInTheDocument()
    expect(document.querySelector('[data-settings-category]')).toBeNull()
    fireEvent.change(filter, { target: { value: 'ctrl+s' } })
    expect(row('save')).toBeInTheDocument()
    fireEvent.change(filter, { target: { value: '' } })
    expect(categoryCard('draw')).toBeInTheDocument()
  })

  it('says when nothing matches', () => {
    shortcuts()
    fireEvent.change(must('#settings-shortcut-filter'), { target: { value: 'zzzz' } })
    expect(screen.getByText('No matches for “zzzz”.')).toBeInTheDocument()
  })

  it('disables Reset all while nothing is customized', () => {
    shortcuts()
    expect(must('[data-settings-reset-all]')).toBeDisabled()
  })

  it('asks before resetting all, and Cancel keeps the changes', () => {
    setChords('tool-line', ['Shift+J'])
    shortcuts()
    fireEvent.click(must('[data-settings-reset-all]'))
    const ask = () => screen.getAllByRole('dialog').find((d) => d.querySelector('[data-settings-reset-all-confirm]'))
    expect(ask()).toBeDefined()
    fireEvent.click(within(ask()!).getByRole('button', { name: 'Cancel' }))
    expect(chordsFor('tool-line')).toEqual(['Shift+J'])
    fireEvent.click(must('[data-settings-reset-all]'))
    fireEvent.click(must('[data-settings-reset-all-confirm]'))
    expect(chordsFor('tool-line')).not.toEqual(['Shift+J'])
    expect(must('[data-settings-reset-all]')).toBeDisabled()
    expect(categoryCard('draw')).not.toHaveAttribute('data-settings-changed')
  })
})

describe('a category sub-page', () => {
  it('lists the category’s commands with key caps or No shortcut, and a breadcrumb back', () => {
    shortcuts()
    openCategory('draw')
    const ids = all('[data-settings-command]').map((e) => e.getAttribute('data-settings-command')!)
    expect([...ids].sort()).toEqual(listed().map((c) => c.id).filter((id) => CATEGORY_COMMANDS.draw.includes(id)).sort())
    for (const chord of chordsFor('tool-rectangle')) expect(row('tool-rectangle').textContent).toContain(chip(chord))
    const bare = ids.find((id) => chordsFor(id).length === 0)
    if (bare !== undefined) expect(row(bare).querySelector('[data-settings-no-shortcut]')).not.toBeNull()
    const crumbs = must('[data-settings-breadcrumb]')
    expect(must('[aria-current="page"]', crumbs)).toHaveTextContent('Draw')
    fireEvent.click(within(crumbs).getByRole('button', { name: 'Keyboard shortcuts' }))
    expect(categoryCard('draw')).toBeInTheDocument()
  })

  it('adds a shortcut by pressing it, and offers Reset only once customized', () => {
    shortcuts()
    openCategory('draw')
    openRow('tool-line')
    expect(row('tool-line').querySelector('[data-settings-reset-command]')).toBeNull()
    record('tool-line', { key: 'j', code: 'KeyJ', shiftKey: true })
    expect(chordsFor('tool-line')).toContain('Shift+J')
    expect(isRecordingChord()).toBe(false)
    expect(row('tool-line').textContent).toContain(chip('Shift+J'))
    fireEvent.click(must('[data-settings-reset-command]', row('tool-line')))
    expect(chordsFor('tool-line')).not.toContain('Shift+J')
    expect(row('tool-line').querySelector('[data-settings-reset-command]')).toBeNull()
  })

  it('removes each shortcut', () => {
    shortcuts()
    openCategory('draw')
    openRow('tool-rectangle')
    const before = chordsFor('tool-rectangle')
    fireEvent.click(must(`[data-settings-remove="${before[0]}"]`, row('tool-rectangle')))
    expect(chordsFor('tool-rectangle')).toEqual(before.slice(1))
  })

  it('warns inline when another command owns the chord, and Reassign moves it', () => {
    shortcuts()
    openCategory('draw')
    openRow('tool-line')
    record('tool-line', { key: 's', code: 'KeyS', ctrlKey: true })
    const alert = within(row('tool-line')).getByRole('alert')
    expect(alert).toHaveTextContent('Save')
    expect(commandForChord('Ctrl+S')).toBe('save')
    expect(within(row('tool-line')).getByRole('button', { name: 'Try Another' })).toBeInTheDocument()
    fireEvent.click(within(row('tool-line')).getByRole('button', { name: 'Reassign' }))
    expect(commandForChord('Ctrl+S')).toBe('tool-line')
  })

  it('refuses a tool gesture key with the same words as the Mac pane', () => {
    shortcuts()
    openCategory('draw')
    openRow('tool-line')
    record('tool-line', { key: 'Enter', code: 'Enter' })
    expect(within(row('tool-line')).getByRole('alert')).toHaveTextContent('belongs to the tools')
    fireEvent.click(within(row('tool-line')).getByRole('button', { name: 'Try Another' }))
    expect(isRecordingChord()).toBe(true)
  })

  it('records Ctrl+F and Ctrl+E instead of focusing search', () => {
    shortcuts()
    openCategory('draw')
    openRow('tool-line')
    record('tool-line', { key: 'f', code: 'KeyF', ctrlKey: true })
    expect(document.activeElement).not.toBe(must('#settings-search'))
    expect([...chordsFor('tool-line'), commandForChord('Ctrl+F')]).toContain('Ctrl+F')
  })

  it('cancels only the recording on Esc', () => {
    const { onClose } = shortcuts()
    openCategory('draw')
    openRow('tool-line')
    record('tool-line', { key: 'Escape', code: 'Escape' })
    expect(isRecordingChord()).toBe(false)
    expect(onClose).not.toHaveBeenCalled()
    expect(row('tool-line')).toBeInTheDocument()
  })
})
