/**
 * Settings ▸ Editing "Copies are linked" on the page, the same setting the
 * Mac's Editing tab shows: on by default, saved the moment it is toggled, and
 * read back from the shared singleton.
 */
import { fireEvent, screen, waitFor } from '@testing-library/react'
import { beforeEach, describe, expect, it, vi } from 'vitest'
import { renderTab } from '../macKit'
import { control, goTo, renderPage } from './pageKit'
import { setCopiesLinked } from '../editing'

vi.mock('../../updater/updateIpc', () => ({
  updaterAvailable: async () => false,
  updateAutoGet: async () => ({ enabled: false, supported: false }),
  updateAutoSet: async (enabled: boolean) => ({ enabled, supported: false }),
}))

const LABEL = 'Copies are linked'

beforeEach(() => {
  localStorage.clear()
  setCopiesLinked(true)
})

describe('the page: Editing', () => {
  const open = () => {
    renderPage()
    goTo('editing')
    return control('editing-copies-linked')
  }

  it('has the copies-linked switch, on by default', () => {
    const sw = open()
    expect(sw).toHaveAccessibleName(LABEL)
    expect(sw).toHaveAttribute('aria-checked', 'true')
  })

  it('saves the switch at once and agrees with the Mac tab', async () => {
    const sw = open()
    fireEvent.click(sw)
    await waitFor(() => expect(sw).toHaveAttribute('aria-checked', 'false'))
    expect(localStorage.getItem('hew.settings.copiesLinked')).toBe('false')
    renderTab('Editing')
    const mac = screen.getAllByRole('switch', { name: LABEL }).find((el) => el !== sw)
    expect(mac).not.toBeChecked()
  })
})
