/**
 * "Tell me when a change reaches linked copies" in both Settings surfaces:
 * the Mac's Editing tab and the Editing page.
 */
import { act, fireEvent, screen, waitFor } from '@testing-library/react'
import { beforeEach, describe, expect, it, vi } from 'vitest'
import { renderTab } from './macKit'
import { goTo, renderPage } from './page/pageKit'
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
  ['the Mac Editing tab', 'switch', () => void renderTab('Editing')],
  ['the Editing page', 'switch', () => {
    renderPage()
    goTo('editing')
  }],
] as const

describe.each(surfaces)('%s: linked-copy notices switch', (_name, role, mount) => {
  const checked = (el: HTMLElement): boolean => el.getAttribute('aria-checked') === 'true'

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
