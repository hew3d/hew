// Where the update mark no longer shows (LIBRARY-PLUGINS-SIDE D34): Settings
// and its gear carry none. The doors that lead to an update carry it, which
// `App.pluginDoors.test.tsx` covers.

import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest'
import { act, cleanup, fireEvent, render, screen } from '@testing-library/react'

const DOT = '[data-plugin-update-dot]'

beforeEach(() => {
  // An empty browser file system: nothing installed.
  const root = {
    getDirectoryHandle: async () => {
      throw new Error('NotFoundError')
    },
  }
  vi.stubGlobal('navigator', { ...navigator, storage: { getDirectory: async () => root } })
})
afterEach(() => {
  cleanup()
  localStorage.clear()
  vi.unstubAllGlobals()
  document.body.innerHTML = ''
})

/** Sets the stored update count, then loads the module fresh. */
function store(count: number) {
  vi.resetModules()
  localStorage.setItem('hew.plugin.updates', String(count))
}

/** Another window writes the count. */
function writtenElsewhere(count: number) {
  act(() => {
    localStorage.setItem('hew.plugin.updates', String(count))
    window.dispatchEvent(new StorageEvent('storage', { key: 'hew.plugin.updates', newValue: String(count) }))
  })
}

describe('the Plugins tab', () => {
  it.each([0, 1])('has no dot with %i updates, nor after another window writes more', async (count) => {
    store(count)
    const { SettingsWindow } = await import('../settings/SettingsWindow')
    render(<SettingsWindow />)
    fireEvent.click(screen.getByRole('tab', { name: 'Plugins' }))
    await screen.findByRole('button', { name: 'Manage plugins…' }, { timeout: 15_000 })
    expect(document.querySelector('.hws-card')).not.toBeNull()
    expect(document.querySelector(DOT)).toBeNull()
    writtenElsewhere(2)
    expect(document.querySelector(DOT)).toBeNull()
  })
})

describe('the Settings page', () => {
  it('has no dot on the Plugins navigation item or page while an update waits', async () => {
    store(1)
    const { SettingsPage } = await import('../settings/page/SettingsPage')
    // The section is a lazy chunk; its first evaluation is not part of the wait.
    await import('./PluginsSettingsPage')
    const noop = () => {}
    render(<SettingsPage onClose={noop} actions={{ openLibrary: noop, managePlugins: noop, reportBug: noop, sentReports: noop, openHelp: noop }} />)
    fireEvent.click(document.getElementById('settings-nav-plugins')!)
    await screen.findByRole('button', { name: 'Manage plugins…' })
    expect(document.querySelector(DOT)).toBeNull()
    writtenElsewhere(2)
    expect(document.querySelector(DOT)).toBeNull()
  })
})
