/**
 * Settings ▸ Editing "Copies are linked" on the Windows page
 * (FluentSettingsPage), the same setting EditingPane shows elsewhere: on by
 * default, saved the moment it is toggled, and read back from the shared
 * singleton.
 */
import { fireEvent, render, screen, waitFor } from '@testing-library/react'
import { beforeEach, describe, expect, it, vi } from 'vitest'
import { EditingPane } from './EditingPane'
import { FluentSettingsPage } from './FluentSettingsPage'
import { setCopiesLinked } from './editing'

vi.mock('../updater/updateIpc', () => ({
  updaterAvailable: async () => false,
  updateAutoGet: async () => ({ enabled: false, supported: false }),
  updateAutoSet: async (enabled: boolean) => ({ enabled, supported: false }),
}))

const LABEL = 'Copies are linked'

beforeEach(() => {
  localStorage.clear()
  setCopiesLinked(true)
})

describe('FluentSettingsPage: Editing', () => {
  it('shows an Editing section with the copies-linked switch, on by default', async () => {
    render(<FluentSettingsPage onBack={() => {}} />)
    await screen.findByText('Editing')
    const sw = screen.getByRole('switch', { name: LABEL })
    expect(sw).toHaveAttribute('aria-checked', 'true')
  })

  it('saves the switch at once and agrees with the Editing pane', async () => {
    render(<FluentSettingsPage onBack={() => {}} />)
    const sw = await screen.findByRole('switch', { name: LABEL })
    fireEvent.click(sw)
    await waitFor(() => expect(sw).toHaveAttribute('aria-checked', 'false'))
    expect(localStorage.getItem('hew.settings.copiesLinked')).toBe('false')
    // The pane on the other platforms reads the same singleton.
    const pane = render(<EditingPane />)
    expect(pane.getByRole('checkbox', { name: LABEL })).not.toBeChecked()
    pane.unmount()
  })
})
