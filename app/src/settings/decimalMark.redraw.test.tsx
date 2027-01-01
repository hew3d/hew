// @vitest-environment jsdom
/**
 * A change of the effective mark reaches what listens to the length-unit
 * channel, so every readout redraws.
 */
import { act, cleanup, fireEvent, render } from '@testing-library/react'
import { afterEach, describe, expect, it, vi } from 'vitest'
import { i18n } from '@lingui/core'
import { setDecimalMarkSetting } from './decimalMark'
import { formatLength, subscribe } from './units'
import { useLengthDisplay } from './useLengthDisplay'
import { SettingsWindow } from './SettingsWindow'

const language = (locale: string) => {
  if (locale !== 'en') i18n.load(locale, {})
  i18n.activate(locale)
}

afterEach(() => {
  cleanup()
  setDecimalMarkSetting('auto')
  language('en')
})

describe('the length-unit channel and the decimal mark', () => {
  it('tells its listeners when the effective mark changes, and only then', () => {
    language('en')
    const heard = vi.fn()
    const off = subscribe(heard)
    setDecimalMarkSetting('period')
    expect(heard).not.toHaveBeenCalled()
    setDecimalMarkSetting('comma')
    expect(heard).toHaveBeenCalledTimes(1)
    setDecimalMarkSetting('auto')
    expect(heard).toHaveBeenCalledTimes(2)
    language('de')
    expect(heard).toHaveBeenCalledTimes(3)
    off()
  })

  it('redraws a component showing a length', () => {
    language('en')
    function Readout() {
      useLengthDisplay()
      return <span>{formatLength(2.5)}</span>
    }
    const view = render(<Readout />)
    expect(view.container.textContent).toBe('2.5 m')
    act(() => setDecimalMarkSetting('comma'))
    expect(view.container.textContent).toBe('2,5 m')
  })
})

describe('Automatic in the decimal mark list', () => {
  it('names what Automatic would give, not the mark now in effect', () => {
    language('en')
    setDecimalMarkSetting('comma')
    const view = render(<SettingsWindow />)
    fireEvent.click(view.getByRole('tab', { name: 'Units' }))
    expect(view.getByRole('option', { name: /^Automatic/ }).textContent).toBe('Automatic (Period)')
    act(() => setDecimalMarkSetting('period'))
    act(() => language('de'))
    expect(view.getByRole('option', { name: /^Automatic/ }).textContent).toBe('Automatic (Comma)')
  })
})
