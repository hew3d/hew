/**
 * "Tell me when a change reaches linked copies" in both Settings surfaces:
 * the Editing pane and the Windows page (FluentSettingsPage).
 */
import { act, fireEvent, render, screen, waitFor } from '@testing-library/react'
import { beforeEach, describe, expect, it, vi } from 'vitest'
import { EditingPane } from './EditingPane'
import { FluentSettingsPage } from './FluentSettingsPage'
import {
  getLinkedCopyNotices,
  setLinkedCopyNoticesOn,
  takeLinkedCopyNotice,
} from './linkedCopyNotices'

vi.mock('../updater/updateIpc', () => ({
  updaterAvailable: async () => false,
  updateAutoGet: async () => ({ enabled: false, supported: false }),
  updateAutoSet: async (enabled: boolean) => ({ enabled, supported: false }),
}))

const LABEL = 'Tell me when a change reaches linked copies'
const ZERO = { on: true, rename: 0, paint: 0, shape: 0 }

beforeEach(() => {
  setLinkedCopyNoticesOn(false)
  setLinkedCopyNoticesOn(true)
})

const surfaces = [
  ['EditingPane', 'checkbox', () => render(<EditingPane />)],
  ['FluentSettingsPage', 'switch', () => render(<FluentSettingsPage onBack={() => {}} />)],
] as const

describe.each(surfaces)('%s: linked-copy notices switch', (_name, role, mount) => {
  const checked = (el: HTMLElement): boolean =>
    role === 'checkbox' ? (el as HTMLInputElement).checked : el.getAttribute('aria-checked') === 'true'

  it('is on by default, and off then on resets the counts', async () => {
    takeLinkedCopyNotice('paint')
    mount()
    const control = await screen.findByRole(role, { name: LABEL })
    expect(checked(control)).toBe(true)
    fireEvent.click(control)
    await waitFor(() => expect(checked(control)).toBe(false))
    expect(getLinkedCopyNotices()).toEqual({ ...ZERO, on: false, paint: 1 })
    fireEvent.click(control)
    await waitFor(() => expect(checked(control)).toBe(true))
    expect(getLinkedCopyNotices()).toEqual(ZERO)
  })

  it('follows a change made elsewhere', async () => {
    mount()
    const control = await screen.findByRole(role, { name: LABEL })
    act(() => setLinkedCopyNoticesOn(false))
    expect(checked(control)).toBe(false)
  })
})
