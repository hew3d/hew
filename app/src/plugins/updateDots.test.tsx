// Where the update mark no longer shows (LIBRARY-PLUGINS-SIDE D34): Settings
// and its gear carry none. The doors that lead to an update carry it, which
// `App.pluginDoors.test.tsx` covers.

import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest'
import { act, cleanup, render, screen } from '@testing-library/react'
import { requiresPreview } from '../test/requiresPreview'

const DOT = '[data-plugin-update-dot]'

beforeEach((ctx) => requiresPreview(ctx, 'plugins'))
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

/** Sets the stored preview switch and count, then loads the module fresh:
 *  the wall reads the switch once, when the app loads. */
function store(on: boolean, count: number) {
  vi.resetModules()
  localStorage.setItem('hew.settings.preview', JSON.stringify({ off: on ? [] : ['plugins'], on: on ? ['plugins'] : [] }))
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
    store(true, count)
    const { SettingsWindow } = await import('../settings/SettingsWindow')
    render(<SettingsWindow />)
    expect(screen.getByRole('tab', { name: 'Plugins' })).toBeInTheDocument()
    expect(document.querySelector(DOT)).toBeNull()
    writtenElsewhere(2)
    expect(document.querySelector(DOT)).toBeNull()
  })
})

describe('the Fluent Settings page', () => {
  it('has no dot on the Plugins section header while an update waits', async () => {
    store(true, 1)
    const { FluentSettingsPage } = await import('../settings/FluentSettingsPage')
    // The section is a lazy chunk; its first evaluation is not part of the wait.
    await import('./PluginsSettings')
    render(<FluentSettingsPage onBack={() => {}} />)
    await screen.findByRole('button', { name: 'Manage plugins…' })
    expect(document.querySelector(DOT)).toBeNull()
    writtenElsewhere(2)
    expect(document.querySelector(DOT)).toBeNull()
  })
})
