/* oxlint-disable lingui/no-unlocalized-strings -- selectors and DOM values, not text. */
/**
 * What the tests of the Settings page share. They find things by DOM id, ARIA
 * role and `data-settings-*` attribute, never by description text.
 */

import { act, fireEvent, render, screen } from '@testing-library/react'
import { vi } from 'vitest'
import { SettingsPage, type SettingsPageActions } from './SettingsPage'
import { settingDomId, type BlockId, type PageId, type SettingId } from '../settingsList'

export function renderPage() {
  const onClose = vi.fn<() => void>()
  const actions = {
    openLibrary: vi.fn<SettingsPageActions['openLibrary']>(),
    managePlugins: vi.fn<SettingsPageActions['managePlugins']>(),
    reportBug: vi.fn<SettingsPageActions['reportBug']>(),
    sentReports: vi.fn<SettingsPageActions['sentReports']>(),
    openHelp: vi.fn<SettingsPageActions['openHelp']>(),
  }
  const view = render(<SettingsPage onClose={onClose} actions={actions} />)
  return { ...view, onClose, actions }
}

export const pageDialog = (): HTMLElement => screen.getByRole('dialog', { name: 'Settings' })

export function must<T extends Element = HTMLElement>(selector: string, root: ParentNode = document): T {
  const el = root.querySelector<T>(selector)
  if (el === null) throw new Error(`nothing matches ${selector}`)
  return el
}

export const all = (selector: string, root: ParentNode = document): HTMLElement[] => [
  ...root.querySelectorAll<HTMLElement>(selector),
]

export const navButton = (id: PageId): HTMLElement | null => document.getElementById(`settings-nav-${id}`)

export function goTo(id: PageId): void {
  fireEvent.click(must(`#settings-nav-${id}`))
}

export const control = (id: SettingId | BlockId): HTMLElement => must(`#${settingDomId(id)}`)

export const card = (id: SettingId | BlockId): HTMLElement => must(`[data-settings-item="${id}"]`)

export const resetButton = (id: SettingId): HTMLElement | null =>
  document.querySelector<HTMLElement>(`[data-settings-reset="${id}"]`)

const radiosOf = (group: HTMLElement): HTMLElement[] => all('[role="radio"], input[type="radio"]', group)

const radioValue = (radio: HTMLElement): string | null =>
  radio.getAttribute('data-value') ?? radio.getAttribute('value')

const radioChecked = (radio: HTMLElement): boolean =>
  radio instanceof HTMLInputElement ? radio.checked : radio.getAttribute('aria-checked') === 'true'

/** The value a control shows, as a string: a select, a slider, a switch
 *  (button or checkbox), a radio group, or a custom dropdown. */
export function valueOf(el: HTMLElement): string {
  if (el instanceof HTMLInputElement && el.type === 'checkbox') return String(el.checked)
  if (el instanceof HTMLSelectElement || el instanceof HTMLInputElement) return el.value
  if (el.getAttribute('role') === 'switch') return el.getAttribute('aria-checked') ?? ''
  if (el.getAttribute('role') === 'radiogroup') {
    const on = radiosOf(el).find(radioChecked)
    return (on && radioValue(on)) ?? ''
  }
  const value = el.getAttribute('data-value')
  if (value === null) throw new Error(`no value on ${el.outerHTML.slice(0, 120)}`)
  return value
}

/** Picks `value` in a control, through events a person's action would make. */
export function choose(el: HTMLElement, value: string): void {
  if (el instanceof HTMLInputElement && el.type === 'checkbox') {
    if (String(el.checked) !== value) fireEvent.click(el)
    return
  }
  if (el instanceof HTMLSelectElement || el instanceof HTMLInputElement) {
    fireEvent.change(el, { target: { value } })
    return
  }
  if (el.getAttribute('role') === 'switch') {
    if (el.getAttribute('aria-checked') !== value) fireEvent.click(el)
    return
  }
  if (el.getAttribute('role') === 'radiogroup') {
    const radio = radiosOf(el).find((r) => radioValue(r) === value)
    if (radio === undefined) throw new Error(`no radio ${value}`)
    fireEvent.click(radio)
    return
  }
  fireEvent.click(el)
  fireEvent.click(must(`[role="option"][data-value="${value}"]`))
}

/** The values a dropdown offers, in order. Leaves it closed. */
export function optionsOf(el: HTMLElement): string[] {
  if (el instanceof HTMLSelectElement) return [...el.options].map((o) => o.value)
  fireEvent.click(el)
  const values = all('[role="option"]').map((o) => o.getAttribute('data-value') ?? '')
  press('Escape')
  return values
}

export function press(key: string, init: KeyboardEventInit = {}, target?: Element | null): KeyboardEvent {
  const event = new KeyboardEvent('keydown', { key, bubbles: true, cancelable: true, ...init })
  act(() => {
    ;(target ?? document.activeElement ?? document.body).dispatchEvent(event)
  })
  return event
}
