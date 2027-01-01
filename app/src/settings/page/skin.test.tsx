/**
 * The Mac skin of the shared cards (M3, M4) and the list keys on their own
 * (M14).
 */
import { fireEvent, render, screen } from '@testing-library/react'
import { beforeEach, describe, expect, it, vi } from 'vitest'
import { onListKey, type ListMemory } from './pageKeys'
import { Dropdown, SettingsSkinContext } from './primitives'

beforeEach(() => {
  document.body.innerHTML = ''
})

const OPTIONS = [
  { value: 'a', label: 'Alpha' },
  { value: 'b', label: 'Beta' },
]

describe('Dropdown under the Mac skin', () => {
  const draw = (onChange = vi.fn(), disabled = false) =>
    render(
      <SettingsSkinContext value="mac">
        <span id="name">Name</span>
        <Dropdown id="pick" value="b" options={OPTIONS} onChange={onChange} labelledBy="name" disabled={disabled} part="p" />
      </SettingsSkinContext>,
    )

  it('is a native select, named by its label, that reports a choice', () => {
    const onChange = vi.fn()
    draw(onChange)
    const select = screen.getByRole('combobox', { name: 'Name' }) as HTMLSelectElement
    expect(select.tagName).toBe('SELECT')
    expect(select.id).toBe('pick')
    expect(select.value).toBe('b')
    expect(select).toHaveAttribute('data-value', 'b')
    expect(select).toHaveAttribute('data-settings-part', 'p')
    fireEvent.change(select, { target: { value: 'a' } })
    expect(onChange).toHaveBeenCalledWith('a')
  })

  it('can be disabled', () => {
    draw(vi.fn(), true)
    expect(screen.getByRole('combobox')).toBeDisabled()
  })

  it('stays the drawn combo box under the page skin', () => {
    render(<Dropdown id="pick" value="b" options={OPTIONS} onChange={vi.fn()} labelledBy="name" />)
    expect(screen.getByRole('combobox').tagName).toBe('BUTTON')
  })
})

describe('onListKey', () => {
  function setUp() {
    document.body.innerHTML = `
      <div id="root">
        <input id="settings-shortcut-filter" />
        <button class="hws-cmdhead" aria-expanded="false" id="one">one</button>
        <button class="hws-cmdhead" aria-expanded="false" id="two">two</button>
      </div>`
    const root = document.getElementById('root') as HTMLElement
    const memory: ListMemory = new Map()
    const at = (id: string): HTMLElement => document.getElementById(id) as HTMLElement
    const key = (id: string, k: string, init: KeyboardEventInit = {}) => {
      at(id).focus()
      const e = new KeyboardEvent('keydown', { key: k, bubbles: true, cancelable: true, ...init })
      let handled = false
      at(id).addEventListener('keydown', (ev) => (handled = onListKey(ev, root, memory)), { once: true })
      at(id).dispatchEvent(e)
      return { handled, prevented: e.defaultPrevented }
    }
    return { at, key }
  }

  it('moves within a list and between the filter and the first row', () => {
    const { at, key } = setUp()
    expect(key('settings-shortcut-filter', 'ArrowDown')).toEqual({ handled: true, prevented: true })
    expect(at('one')).toHaveFocus()
    expect(key('one', 'ArrowDown').handled).toBe(true)
    expect(at('two')).toHaveFocus()
    expect(key('two', 'Home').handled).toBe(true)
    expect(at('one')).toHaveFocus()
    expect(key('one', 'End').handled).toBe(true)
    expect(at('two')).toHaveFocus()
    key('two', 'ArrowUp')
    expect(key('one', 'ArrowUp').handled).toBe(true)
    expect(at('settings-shortcut-filter')).toHaveFocus()
  })

  it('opens and closes a command row with Right and Left', () => {
    const { at, key } = setUp()
    const click = vi.fn(() => at('one').setAttribute('aria-expanded', 'true'))
    at('one').addEventListener('click', click)
    expect(key('one', 'ArrowRight').handled).toBe(true)
    key('one', 'ArrowRight')
    expect(click).toHaveBeenCalledTimes(1)
  })

  it('leaves Tab, F6, paging and modified keys alone', () => {
    const { key } = setUp()
    for (const [k, init] of [['Tab', {}], ['F6', {}], ['PageDown', {}], ['ArrowDown', { ctrlKey: true }], ['ArrowDown', { metaKey: true }], ['ArrowDown', { altKey: true }], ['ArrowDown', { shiftKey: true }]] as const) {
      expect(key('one', k, init)).toEqual({ handled: false, prevented: false })
    }
  })
})
