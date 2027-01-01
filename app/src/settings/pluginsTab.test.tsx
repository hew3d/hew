import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest'
import { act, cleanup, fireEvent, render, screen, waitFor } from '@testing-library/react'
import * as LogStore from '../log/LogStore'
import { CHECK_LABEL, DEV_NOTE, INTRO, listed, settingsInstaller, unreadable, type FakeOptions } from '../plugins/settingsPluginsKit'

/**
 * Settings > Plugins (docs/design/plugins/LIBRARY-PLUGINS-SIDE.md D20, D21):
 * the tab is always there, and holds a summary, the way to the Library, one
 * card with an on/off switch per plugin, and on the desktop Developer mode.
 * Plugins themselves are installed and removed in the Library.
 */

const seam = vi.hoisted(() => ({
  inst: null as unknown,
  tauri: false,
  invoke: vi.fn(async (_cmd: string, _args?: unknown): Promise<unknown> => undefined),
  closed: vi.fn(),
}))
vi.mock('../plugins/installer', async (importOriginal) => {
  const actual = await importOriginal<typeof import('../plugins/installer')>()
  return { ...actual, pluginInstaller: () => seam.inst ?? actual.pluginInstaller() }
})
vi.mock('../io/fileHost', async (importOriginal) => {
  const actual = await importOriginal<typeof import('../io/fileHost')>()
  return {
    ...actual,
    get isTauri() {
      return seam.tauri
    },
  }
})
vi.mock('@tauri-apps/api/core', async (importOriginal) => ({
  ...(await importOriginal<typeof import('@tauri-apps/api/core')>()),
  invoke: seam.invoke,
}))
vi.mock('@tauri-apps/api/event', async (importOriginal) => ({
  ...(await importOriginal<typeof import('@tauri-apps/api/event')>()),
  listen: async () => () => {},
  emit: async () => {},
}))
vi.mock('@tauri-apps/api/webviewWindow', () => ({
  getCurrentWebviewWindow: () => ({ listen: async () => () => {}, close: seam.closed }),
}))

async function settings() {
  vi.resetModules()
  const { SettingsWindow } = await import('./SettingsWindow')
  return render(<SettingsWindow />)
}

/** Settings on the Plugins tab, over a stand-in installer. */
async function pane(options: FakeOptions = {}) {
  const fake = settingsInstaller(options)
  seam.inst = fake.inst
  const view = await settings()
  fireEvent.click(screen.getByRole('tab', { name: 'Plugins' }))
  await screen.findByRole('button', { name: 'Manage plugins…' })
  return { ...fake, ...view }
}

const words = (): string => screen.getByRole('tabpanel').textContent ?? ''

/** Another window writes the update count. */
function updatesElsewhere(count: number) {
  act(() => {
    localStorage.setItem('hew.plugin.updates', String(count))
    window.dispatchEvent(new StorageEvent('storage', { key: 'hew.plugin.updates', newValue: String(count) }))
  })
}

beforeEach(() => {
  seam.inst = null
  seam.tauri = false
  seam.invoke.mockClear()
  seam.closed.mockClear()
  LogStore.clear()
})
afterEach(() => {
  cleanup()
  localStorage.clear()
  vi.unstubAllGlobals()
})

describe('Settings > Plugins', () => {

  it('has the intro and the way to the Library on a card', async () => {
    // The real web installer over an empty browser file system.
    const root = {
      getDirectoryHandle: async () => {
        throw new Error('NotFoundError')
      },
    }
    vi.stubGlobal('navigator', { ...navigator, storage: { getDirectory: async () => root } })
    await settings()
    fireEvent.click(screen.getByRole('tab', { name: 'Plugins' }))
    expect(await screen.findByText('No plugins are installed.')).toBeInTheDocument()
    expect(screen.getByText(INTRO)).toBeInTheDocument()
    expect(screen.getByRole('button', { name: 'Manage plugins…' })).toBeEnabled()
    expect(screen.getByRole('button', { name: 'Manage plugins…' }).closest('.hws-card')).not.toBeNull()
  })

  // "Check for new and changed items" is defined once, on Library (D7).
  it('has no check switch of its own; the Library tab has it', async () => {
    await pane()
    expect(screen.queryByRole('switch', { name: CHECK_LABEL })).toBeNull()
    expect(screen.queryByRole('checkbox', { name: CHECK_LABEL })).toBeNull()
    expect(document.querySelector('[data-plugins-settings]')!.textContent).not.toContain(CHECK_LABEL)
    fireEvent.click(screen.getByRole('tab', { name: 'Library' }))
    expect(screen.getByRole('switch', { name: CHECK_LABEL })).toBeChecked()
  })

  it('has one card with a switch per plugin, and nothing that installs', async () => {
    const p = await pane({ rows: [listed('com.example.one'), listed('com.example.two', false)] })
    const one = await screen.findByRole('switch', { name: 'Name of com.example.one' })
    const two = screen.getByRole('switch', { name: 'Name of com.example.two' })
    expect(one).toBeChecked()
    expect(two).not.toBeChecked()
    expect(one.closest('.hws-card')).not.toBe(two.closest('.hws-card'))
    expect(screen.queryByRole('button', { name: 'Install…' })).toBeNull()
    expect(screen.queryByRole('region', { name: 'Get plugins' })).toBeNull()
    expect(screen.queryByLabelText('Plugin package')).toBeNull()
    // Nothing fetches the plugin list.
    await new Promise((r) => setTimeout(r, 20))
    expect(p.count('indexRefresh')).toBe(0)
  })

  it('counts installed and updates, and each switch says which are on', async () => {
    localStorage.setItem('hew.plugin.updates', '2')
    await pane({ rows: [listed('com.example.one'), listed('com.example.two'), listed('com.example.off', false), unreadable('com.example.bad')] })
    await waitFor(() => expect(words()).toContain('4 plugins installed'))
    // An unreadable record is installed, and has no switch.
    expect(screen.getAllByRole('switch')).toHaveLength(3)
    expect(screen.getAllByRole('switch', { checked: true })).toHaveLength(2)
    expect(words()).toContain('2 plugins have updates. Choose Manage plugins… to install them.')
  })

  it('uses the singular for one', async () => {
    localStorage.setItem('hew.plugin.updates', '1')
    await pane({ rows: [listed('com.example.one')] })
    await waitFor(() => expect(words()).toMatch(/1 plugin installed(?!s)/))
    expect(words()).toContain('1 plugin has an update.')
  })

  it('says nothing about updates with none waiting', async () => {
    await pane({ rows: [listed('com.example.one', false)] })
    expect(await screen.findByRole('switch', { name: 'Name of com.example.one' })).not.toBeChecked()
    expect(words()).not.toMatch(/has an update|have updates/)
  })

  // The desktop shell asks in its own system alert (M15): no sheet here.
  it('turns a plugin on and off through the installer, with no sheet on the desktop', async () => {
    seam.tauri = true
    const fake = settingsInstaller({ tier: 'desktop', rows: [listed('com.example.one', false)] })
    const setEnabled = vi.fn(async () => [] as string[])
    Object.assign(fake.inst, { setEnabled })
    seam.inst = fake.inst
    await settings()
    fireEvent.click(screen.getByRole('tab', { name: 'Plugins' }))
    fireEvent.click(await screen.findByRole('switch', { name: 'Name of com.example.one' }))
    await waitFor(() => expect(setEnabled).toHaveBeenCalledWith('com.example.one', true))
    expect(screen.queryByRole('dialog')).toBeNull()
  })

  it('follows an update count written by another window', async () => {
    await pane({ rows: [listed('com.example.one')] })
    await screen.findByRole('switch', { name: 'Name of com.example.one' })
    expect(words()).not.toMatch(/has an update|have updates/)
    updatesElsewhere(3)
    expect(words()).toContain('3 plugins have updates.')
    updatesElsewhere(0)
    expect(words()).not.toMatch(/has an update|have updates/)
  })

  it('counts again on the installer’s change event, and stops listening when it goes', async () => {
    const p = await pane({ rows: [] })
    expect(await screen.findByText('No plugins are installed.')).toBeInTheDocument()
    expect(p.count('list')).toBe(1)
    act(() => p.set([listed('com.example.one')]))
    await waitFor(() => expect(words()).toContain('1 plugin installed'))
    expect(screen.getByRole('switch', { name: 'Name of com.example.one' })).toBeInTheDocument()
    expect(screen.queryByText('No plugins are installed.')).toBeNull()
    expect(p.count('list')).toBe(2)
    fireEvent.click(screen.getByRole('tab', { name: 'Units' }))
    expect(p.listeners.size).toBe(0)
  })

  it('says Loading… until the list answers', async () => {
    await pane({ list: () => new Promise(() => {}) })
    expect(screen.getByText('Loading…')).toBeInTheDocument()
    expect(screen.queryByText('No plugins are installed.')).toBeNull()
    expect(words()).not.toMatch(/plugins? installed|\d+ turned on/)
  })

  it('shows why the list could not be read', async () => {
    await pane({ list: () => Promise.reject('store_failed: The plugin store could not be read.') })
    expect(await screen.findByText('The plugin store could not be read.')).toBeInTheDocument()
    expect(screen.queryByText('Loading…')).toBeNull()
    expect(screen.getByRole('button', { name: 'Manage plugins…' })).toBeEnabled()
  })

  it('the Library tab’s check setting follows other windows', async () => {
    await pane()
    fireEvent.click(screen.getByRole('tab', { name: 'Library' }))
    const check = screen.getByRole('switch', { name: CHECK_LABEL })
    expect(check).toBeChecked()
    fireEvent.click(check)
    expect(localStorage.getItem('hew.settings.checkSources')).toBe('false')
    expect(check).not.toBeChecked()
    act(() => {
      localStorage.setItem('hew.settings.checkSources', 'true')
      window.dispatchEvent(new StorageEvent('storage', { key: 'hew.settings.checkSources', newValue: 'true' }))
    })
    expect(check).toBeChecked()
  })

  it('has no Developer mode switch on the web', async () => {
    await pane()
    expect(screen.queryByRole('switch', { name: 'Developer mode' })).toBeNull()
    expect(screen.queryByText(DEV_NOTE)).toBeNull()
  })

  it('in the Settings window, Manage plugins… opens the Library on Plugins and Settings stays', async () => {
    seam.tauri = true
    await pane({ tier: 'desktop' })
    fireEvent.click(screen.getByRole('button', { name: 'Manage plugins…' }))
    const opened = () => seam.invoke.mock.calls.filter(([cmd]) => cmd === 'open_library_window')
    await waitFor(() => expect(opened()).toHaveLength(1))
    expect(opened()[0][1]).toEqual({ side: 'plugins' })
    await new Promise((r) => setTimeout(r, 20))
    expect(seam.closed).not.toHaveBeenCalled()
    expect(seam.invoke.mock.calls.map(([cmd]) => cmd).filter((c) => /close/.test(c))).toEqual([])
    expect(screen.getByRole('button', { name: 'Manage plugins…' })).toBeInTheDocument()
  })
})

// The Developer mode switch is the shell's own state, which it asks natively
// before turning on; what Settings shows is for display.
describe('Settings > Plugins on the desktop: Developer mode', () => {
  beforeEach(() => {
    seam.tauri = true
  })

  const sw = async () => {
    const el = await screen.findByRole('switch', { name: 'Developer mode' })
    await waitFor(() => expect(el).not.toBeDisabled())
    return el
  }

  it('shows the switch and its note as the shell says, and turns it on through the shell', async () => {
    const p = await pane({ tier: 'desktop', devMode: false })
    const el = await sw()
    expect(el).not.toBeChecked()
    expect(screen.getByText(DEV_NOTE)).toBeInTheDocument()
    fireEvent.click(el)
    await waitFor(() => expect(p.calls).toContain('setDevMode:true'))
    await waitFor(() => expect(el).toBeChecked())
  })

  it('takes a "no" in the native confirmation quietly, and says nothing when another dialog is open', async () => {
    const p = await pane({ tier: 'desktop', devMode: false })
    const el = await sw()
    p.next.setDevMode = () => Promise.reject('developer_mode_declined: Developer mode was left off.')
    fireEvent.click(el)
    await waitFor(() => expect(p.count('setDevMode:true')).toBe(1))
    await waitFor(() => expect(p.count('devMode')).toBeGreaterThanOrEqual(2))
    expect(el).not.toBeChecked()
    expect(screen.queryByRole('alert')).toBeNull()
    expect(screen.queryByRole('status')).toBeNull()
    p.next.setDevMode = () => Promise.reject('confirmation_open: raw')
    fireEvent.click(el)
    await waitFor(() => expect(p.count('setDevMode:true')).toBe(2))
    await waitFor(() => expect(el).not.toBeChecked())
    // The shell brings the open question to the front; the page adds nothing.
    expect(screen.queryByRole('alert')).toBeNull()
    expect(screen.queryByRole('status')).toBeNull()
  })

  it("shows what the shell says after a change, not the page's own idea of it", async () => {
    const p = await pane({ tier: 'desktop', devMode: false })
    const el = await sw()
    p.next.setDevMode = async () => {
      p.shellSays(false)
      return true
    }
    fireEvent.click(el)
    await waitFor(() => expect(p.count('devMode')).toBeGreaterThanOrEqual(2))
    await waitFor(() => expect(el).not.toBeChecked())
  })
})
