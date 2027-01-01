/**
 * Settings ▸ General "Automatically download and install updates", in both
 * layouts (the Mac's tab and the page) on the shared hook:
 * shown only where the updater exists and the shell says it can work, saved
 * the moment it is toggled.
 */
import { fireEvent, screen, waitFor } from '@testing-library/react'
import { beforeEach, describe, expect, it, vi } from 'vitest'
import { renderTab } from './macKit'
import { goTo, renderPage } from './page/pageKit'

const m = vi.hoisted(() => ({
  available: true,
  auto: { enabled: false, supported: true },
  set: [] as boolean[],
  reads: 0,
  failAfter: Infinity,
}))

vi.mock('../updater/updateIpc', () => ({
  updaterAvailable: async () => m.available,
  updateAutoGet: async () => {
    if (++m.reads > m.failAfter) throw new Error('refused')
    await new Promise((r) => setTimeout(r, 5))
    return { ...m.auto }
  },
  updateAutoSet: async (enabled: boolean) => {
    m.set.push(enabled)
    m.auto = { ...m.auto, enabled }
    return { ...m.auto }
  },
}))

beforeEach(() => {
  m.available = true
  m.auto = { enabled: false, supported: true }
  m.set = []
  m.reads = 0
  m.failAfter = Infinity
})

const LABEL = 'Automatically download and install updates'

const LAYOUTS = [
  ['the Mac General tab', 'switch', () => void renderTab('General')],
  ['the General page', 'switch', () => {
    renderPage()
    goTo('general')
  }],
] as const

describe.each(LAYOUTS)('%s: automatic updates', (_name, role, mount) => {
  const checked = (el: HTMLElement): boolean => el.getAttribute('aria-checked') === 'true'
  const control = () => screen.queryByRole(role, { name: LABEL })

  it('saves at once when toggled', async () => {
    mount()
    const el = await screen.findByRole(role, { name: LABEL })
    expect(checked(el)).toBe(false)
    fireEvent.click(el)
    await waitFor(() => expect(m.set).toEqual([true]))
    await waitFor(() => expect(checked(el)).toBe(true))
  })

  it('shows the stored value', async () => {
    m.auto = { enabled: true, supported: true }
    mount()
    await waitFor(() => expect(control()).not.toBeNull())
    await waitFor(() => expect(checked(control()!)).toBe(true))
  })

  it.each([Infinity, 1])('never draws a value it has not read (reads failing after %s)', async (failAfter) => {
    m.auto = { enabled: true, supported: true }
    m.failAfter = failAfter
    mount()
    const drawn: boolean[] = []
    const watch = new MutationObserver(() => {
      const el = control()
      if (el !== null) drawn.push(checked(el))
    })
    watch.observe(document.body, { subtree: true, childList: true, attributes: true })
    await new Promise((r) => setTimeout(r, 40))
    watch.disconnect()
    expect(drawn).not.toContain(false)
    expect(checked(control()!)).toBe(true)
  })

  it('is absent when the copy cannot install by itself', async () => {
    m.auto = { enabled: false, supported: false }
    mount()
    await new Promise((r) => setTimeout(r, 20))
    expect(control()).toBeNull()
  })

  it('is absent without an updater (web, preview)', async () => {
    m.available = false
    mount()
    await new Promise((r) => setTimeout(r, 20))
    expect(control()).toBeNull()
  })
})
