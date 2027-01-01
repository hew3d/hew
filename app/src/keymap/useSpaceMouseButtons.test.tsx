// @vitest-environment jsdom
/** A 3D mouse button runs its command where a bare key would, and nowhere else. */
import { renderHook } from '@testing-library/react'
import { afterEach, beforeEach, expect, it, vi } from 'vitest'
import { reportPress } from '../input/navigationDevice'
import { setSpaceMouseButtons } from '../settings/spaceMouseButtons'
import { useSpaceMouseButtons } from './useSpaceMouseButtons'

const run = vi.fn()
let welcome = false

beforeEach(() => {
  localStorage.clear()
  run.mockClear()
  welcome = false
  document.body.innerHTML = ''
  vi.spyOn(document, 'hasFocus').mockReturnValue(true)
  setSpaceMouseButtons([{ button: 1, command: 'undo' }, { button: 2, command: 'open-settings' }, { button: 3, command: '' }])
  renderHook(() => useSpaceMouseButtons({ run, welcomeOpen: () => welcome }))
})
afterEach(() => vi.restoreAllMocks())

const cover = (html: string) => {
  document.body.innerHTML = html
}

it('runs the command bound to the button pressed', () => {
  reportPress(1)
  expect(run).toHaveBeenCalledWith('undo')
  reportPress(3)
  reportPress(9)
  expect(run).toHaveBeenCalledTimes(1)
})

it('runs nothing in a window without the focus', () => {
  vi.spyOn(document, 'hasFocus').mockReturnValue(false)
  reportPress(1)
  expect(run).not.toHaveBeenCalled()
})

it('runs nothing while a text field has the keyboard', () => {
  cover('<input id="field" />')
  document.getElementById('field')!.focus()
  reportPress(1)
  expect(run).not.toHaveBeenCalled()
})

it('runs nothing under the welcome screen or a dialog', () => {
  welcome = true
  reportPress(1)
  welcome = false
  cover('<div role="dialog"></div>')
  reportPress(1)
  expect(run).not.toHaveBeenCalled()
})

it('runs only the commands that work over the Settings page while it is up', () => {
  cover('<div data-settings-page=""></div>')
  reportPress(1)
  expect(run).not.toHaveBeenCalled()
  reportPress(2)
  expect(run).toHaveBeenCalledWith('open-settings')
})
