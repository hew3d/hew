/**
 * The panes of the Mac's Settings window: the style scope and keyed tab panel
 * (M2 to M8), the error line (M9) and the actions of its blocks (M10).
 */
import { act, fireEvent, render, screen, waitFor } from '@testing-library/react'
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest'
import { listed, settingsInstaller } from '../plugins/settingsPluginsKit'
import { resetAllChords, setChords } from '../keymap/keymap'
import { renderTab } from './macKit'
import { SettingsWindow } from './SettingsWindow'

const seam = vi.hoisted(() => ({
  inst: null as unknown,
  invoke: vi.fn(async (_cmd: string, _args?: unknown): Promise<unknown> => undefined),
  closed: vi.fn(),
  listen: vi.fn(async (_event: string, _fn: unknown) => () => {}),
}))
vi.mock('../io/fileHost', async (original) => ({
  ...(await original<typeof import('../io/fileHost')>()),
  isTauri: true,
}))
vi.mock('../platform', async (original) => ({
  ...(await original<typeof import('../platform')>()),
  isMac: true,
}))
vi.mock('../updater/updateIpc', async (original) => ({
  ...(await original<typeof import('../updater/updateIpc')>()),
  updaterAvailable: () => Promise.resolve(false),
}))
vi.mock('../plugins/installer', async (original) => {
  const actual = await original<typeof import('../plugins/installer')>()
  return { ...actual, pluginInstaller: () => seam.inst ?? actual.pluginInstaller() }
})
vi.mock('@tauri-apps/api/core', async (original) => ({
  ...(await original<typeof import('@tauri-apps/api/core')>()),
  invoke: seam.invoke,
}))
vi.mock('@tauri-apps/api/event', () => ({ listen: async () => () => {}, emit: async () => {} }))
vi.mock('@tauri-apps/api/webviewWindow', () => ({
  getCurrentWebviewWindow: () => ({ listen: seam.listen, close: seam.closed }),
}))

beforeEach(() => {
  localStorage.clear()
  resetAllChords()
  seam.inst = settingsInstaller({ tier: 'desktop', rows: [listed('com.example.one')] }).inst
  seam.invoke.mockReset()
  seam.invoke.mockImplementation(async (cmd: string) =>
    cmd === 'get_server_setting'
      ? { mode: 'cloud', origin: 'https://app.hew3d.com', uploadKey: '' }
      : cmd === 'fit_settings_window'
        ? { height: 520, capped: false }
        : undefined,
  )
  seam.closed.mockClear()
  seam.listen.mockClear()
})
afterEach(() => {
  document.body.innerHTML = ''
})

const panel = () => screen.getByRole('tabpanel')
const tab = (name: string) => screen.getByRole('tab', { name })
const calls = (name: string) => seam.invoke.mock.calls.filter(([cmd]) => cmd === name)
const manage = () => screen.findByRole('button', { name: 'Manage plugins…' }, { timeout: 15_000 })

describe('the pane container (M2, M3, M8)', () => {
  it('is the tab panel: the style scope and scroller under the Mac skin, focusable', () => {
    render(<SettingsWindow />)
    expect(panel()).toHaveClass('hws', 'hws-scroll')
    expect(panel()).not.toHaveClass('hws-page')
    expect(panel()).toHaveAttribute('data-settings-skin', 'mac')
    expect(panel()).toHaveAttribute('tabindex', '-1')
    expect(panel().id).toBe('settings-pane-general')
    expect(panel()).toHaveAttribute('aria-labelledby', 'settings-tab-general')
  })

  it('leaves the tab strip outside the style scope', () => {
    render(<SettingsWindow />)
    expect(screen.getByRole('tablist').closest('.hws')).toBeNull()
    expect(document.querySelector('.hws [role="tab"]')).toBeNull()
  })

  it('is a new element on each tab, so scroll and block state start over', () => {
    render(<SettingsWindow />)
    const general = panel()
    fireEvent.click(tab('Units'))
    expect(panel()).not.toBe(general)
    expect(general.isConnected).toBe(false)
  })

  it('draws the sections with the shared heading, and never flashes a card', () => {
    render(<SettingsWindow />)
    fireEvent.click(tab('General'))
    expect(panel().querySelector('[data-settings-item="language"] .hws-card')).not.toBeNull()
    expect(panel().querySelector('[data-settings-flash]')).toBeNull()
    fireEvent.click(tab('Advanced'))
    expect(panel().querySelector('[data-settings-item="debug-mode"] .hws-card')).not.toBeNull()
  })

  it('draws plain settings without an icon; block cards keep theirs', () => {
    renderTab('Library')
    expect(panel().querySelector('[data-settings-item="library-check-updates"] .hws-card')).not.toBeNull()
    expect(panel().querySelector('[data-settings-item="library-check-updates"] .hws-rowicon')).toBeNull()
    expect(panel().querySelector('[data-settings-item="library-folder"] .hws-rowicon')).not.toBeNull()
  })

  it('draws a drop-down as a native select (M4)', () => {
    renderTab('Appearance')
    const theme = screen.getByRole('combobox', { name: /App theme/ })
    expect(theme.tagName).toBe('SELECT')
    expect(theme.closest('[data-settings-item="theme"] .hws-card')).not.toBeNull()
  })

  it('draws the Reset-all flyout inside the style scope (M5)', () => {
    setChords('tool-line', ['Shift+J'])
    renderTab('Keyboard shortcuts')
    fireEvent.click(document.querySelector('[data-settings-reset-all]')!)
    const flyout = screen.getByRole('dialog', { name: 'Reset all shortcuts?' })
    expect(panel()).toContainElement(flyout)
  })

  it('still hears the Edit menu for its text fields', async () => {
    render(<SettingsWindow />)
    await waitFor(() => expect(seam.listen).toHaveBeenCalledWith('menu-action', expect.any(Function)))
  })
})

describe('block actions (M10)', () => {
  it('Sources opens the Library window and leaves Settings open', async () => {
    renderTab('Library')
    const sources = document.getElementById('settings-library-sources')!
    fireEvent.click(sources)
    await waitFor(() => expect(calls('open_library_window')).toHaveLength(1))
    expect((calls('open_library_window')[0][1] as { side?: string } | undefined)?.side).toBeUndefined()
    await act(async () => new Promise((r) => setTimeout(r, 10)))
    expect(seam.closed).not.toHaveBeenCalled()
    expect(screen.queryByRole('alert')).toBeNull()
    expect(panel().id).toBe('settings-pane-library')
  })

  it('Manage plugins… opens the Library on Plugins and leaves Settings open', async () => {
    renderTab('Plugins')
    fireEvent.click(await manage())
    await waitFor(() => expect(calls('open_library_window')).toHaveLength(1))
    expect(calls('open_library_window')[0][1]).toEqual({ side: 'plugins' })
    expect(seam.closed).not.toHaveBeenCalled()
    expect(document.querySelector('[data-plugins-settings] .hws-card')).not.toBeNull()
  })
})

describe('the pane error line (M9)', () => {
  const refuse = () =>
    seam.invoke.mockImplementation(async (cmd: string) => {
      if (cmd === 'open_library_window') throw 'the window could not be opened'
      return cmd === 'fit_settings_window' ? { height: 520, capped: false } : undefined
    })
  const line = () => screen.findByText(/the window could not be opened/)

  it.each([
    ['Sources', 'Library', async () => document.getElementById('settings-library-sources')!],
    ['Manage plugins…', 'Plugins', manage],
  ] as const)('shows why %s failed, above the pane’s content', async (_name, page, control) => {
    refuse()
    renderTab(page)
    const el = await control()
    fireEvent.click(el)
    const text = await line()
    const bar = text.closest('.hws-message')!
    expect(bar).toHaveAttribute('role', 'alert')
    expect(bar.compareDocumentPosition(el) & Node.DOCUMENT_POSITION_FOLLOWING).toBeTruthy()
  })

  it('is cleared when the tab changes', async () => {
    refuse()
    renderTab('Library')
    fireEvent.click(document.getElementById('settings-library-sources')!)
    await line()
    fireEvent.click(tab('Units'))
    expect(screen.queryByRole('alert')).toBeNull()
    fireEvent.click(tab('Library'))
    expect(screen.queryByRole('alert')).toBeNull()
  })
})
