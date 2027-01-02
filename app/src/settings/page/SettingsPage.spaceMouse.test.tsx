// @vitest-environment jsdom
/**
 * The 3D Mouse page: the three switches, an axis card's controls and reset,
 * and adding a device button by pressing it.
 */
import { act, fireEvent, screen, waitFor } from '@testing-library/react'
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest'
import '@testing-library/jest-dom/vitest'

vi.mock('../../io/fileHost', async (original) => ({
  ...(await original<typeof import('../../io/fileHost')>()),
  isTauri: true,
}))
const shell = vi.hoisted(() => ({ present: true }))
vi.mock('../../input/spaceMouseReader', () => ({ spaceMousePresent: () => Promise.resolve(shell.present) }))

import { onDevicePress, reportPress } from '../../input/navigationDevice'
import { SETTINGS_ESCAPE_CHILD } from '../../settingsEscape'
import { DEFAULT_SPACE_MOUSE_SETTINGS, getSpaceMouseSettings, setSpaceMouseSettings } from '../spaceMouse'
import { getSpaceMouseButtons, setSpaceMouseButtons } from '../spaceMouseButtons'
import { control, goTo, must, pageDialog, press, renderPage } from './pageKit'

const escapeChild = () => document.querySelector(`[${SETTINGS_ESCAPE_CHILD}]`)

beforeEach(() => {
  localStorage.clear()
  setSpaceMouseSettings(DEFAULT_SPACE_MOUSE_SETTINGS)
  setSpaceMouseButtons([])
  shell.present = true
  vi.spyOn(document, 'hasFocus').mockReturnValue(true)
})
afterEach(() => vi.restoreAllMocks())

function open() {
  renderPage()
  goTo('spacemouse')
}
const axisCard = (i: number) => must(`#settings-spacemouse-axes-${i}`)

describe('the 3D Mouse page', () => {
  it('turns the horizon lock and the two marks on and off', () => {
    open()
    for (const [id, key] of [
      ['spacemouse-lock-horizon', 'lockHorizon'],
      ['spacemouse-show-pivot', 'showPivot'],
      ['spacemouse-show-crosshair', 'showCrosshair'],
    ] as const) {
      fireEvent.click(control(id))
      expect(getSpaceMouseSettings()[key]).toBe(false)
    }
  })

  it('has a card for each of the six axes, which turns off, reverses and tunes that axis alone', () => {
    open()
    expect(document.querySelectorAll('#settings-spacemouse-axes .hws-card')).toHaveLength(6)
    const card = axisCard(4)
    expect(card).toHaveTextContent('Roll')
    fireEvent.click(must('#settings-spacemouse-axes-4-reverse'))
    fireEvent.change(must('#settings-spacemouse-axes-4-sensitivity'), { target: { value: '19' } })
    expect(getSpaceMouseSettings().axes[4]).toEqual({ enabled: true, reversed: true, sensitivity: 2 })
    fireEvent.click(must('#settings-spacemouse-axes-4-enabled'))
    expect(getSpaceMouseSettings().axes[4].enabled).toBe(false)
    expect(must('#settings-spacemouse-axes-4-reverse')).toBeDisabled()
    expect(must('#settings-spacemouse-axes-4-sensitivity')).toBeDisabled()
    expect(getSpaceMouseSettings().axes.filter((_, i) => i !== 4)).toEqual(DEFAULT_SPACE_MOUSE_SETTINGS.axes.slice(1))
  })

  it('resets one axis, and shows the button only while the axis differs', () => {
    open()
    expect(axisCard(0).querySelector('[data-settings-reset]')).toBeNull()
    fireEvent.click(must('#settings-spacemouse-axes-0-reverse'))
    expect(axisCard(1).querySelector('[data-settings-reset]')).toBeNull()
    fireEvent.click(must('[data-settings-reset]', axisCard(0)))
    expect(getSpaceMouseSettings()).toEqual(DEFAULT_SPACE_MOUSE_SETTINGS)
    expect(axisCard(0).querySelector('[data-settings-reset]')).toBeNull()
  })
})

describe('device buttons', () => {
  const add = () => fireEvent.click(must('[data-settings-part="add"]'))

  it('adds the button pressed, and runs nothing meanwhile', () => {
    const ran = vi.fn()
    const stop = onDevicePress(ran)
    open()
    add()
    expect(must('.hws-rec')).toHaveTextContent('Press a button')
    act(() => reportPress(7))
    expect(ran).not.toHaveBeenCalled()
    expect(getSpaceMouseButtons()).toEqual([{ button: 7, command: '' }])
    expect(document.querySelector('.hws-rec')).toBeNull()
    // No longer listening: a press is a command's again.
    act(() => reportPress(7))
    expect(ran).toHaveBeenCalledWith(7)
    stop()
  })

  it('highlights a button already listed and adds nothing', () => {
    setSpaceMouseButtons([{ button: 3, command: 'undo' }])
    open()
    add()
    act(() => reportPress(3))
    expect(getSpaceMouseButtons()).toEqual([{ button: 3, command: 'undo' }])
    expect(must('[data-settings-button="3"]')).toHaveClass('hws-flash')
  })

  it('takes Escape for itself while it listens, and leaves the press alone without the focus', () => {
    open()
    add()
    expect(escapeChild()).not.toBeNull()
    vi.spyOn(document, 'hasFocus').mockReturnValue(false)
    act(() => reportPress(5))
    expect(getSpaceMouseButtons()).toEqual([])
    act(() => void press('Escape'))
    expect(document.querySelector('.hws-rec')).toBeNull()
    expect(escapeChild()).toBeNull()
    // Settings itself stays open.
    expect(pageDialog()).toBeInTheDocument()
    expect(must('[data-settings-part="add"]')).toHaveFocus()
  })

  it('removes a button', () => {
    setSpaceMouseButtons([{ button: 3, command: 'undo' }, { button: 4, command: '' }])
    open()
    fireEvent.click(screen.getByRole('button', { name: 'Remove Button 3' }))
    expect(getSpaceMouseButtons()).toEqual([{ button: 4, command: '' }])
  })
})

it('says at the top of the page that there is no 3D mouse to read, while there is none', async () => {
  shell.present = false
  open()
  await waitFor(() => expect(control('spacemouse-missing')).toHaveTextContent('No 3D mouse found'))
  const items = [...document.querySelectorAll('[data-settings-item]')].map((el) => el.getAttribute('data-settings-item'))
  expect(items[0]).toBe('spacemouse-missing')
})

it('says nothing of the kind while there is one', async () => {
  open()
  await act(async () => {})
  expect(document.querySelector('[data-settings-item="spacemouse-missing"]')).toBeNull()
})
