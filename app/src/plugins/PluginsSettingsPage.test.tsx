// @vitest-environment jsdom
/**
 * Settings > Plugins on the full page (Windows, Linux and web): drawn with the
 * page's own cards and switches, with each plugin's on/off switch in place.
 */
import { act, cleanup, fireEvent, render, screen, waitFor } from '@testing-library/react'
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest'
import { UPDATES_KEY } from '../settings/pluginUpdateMark'
import { errorText, PluginError } from './pluginError'
import { PluginsSettingsPage } from './PluginsSettingsPage'
import { INTRO, listed, settingsInstaller, unreadable, type FakeOptions } from './settingsPluginsKit'
import type { Listed } from './types'

beforeEach(() => localStorage.clear())
afterEach(() => {
  cleanup()
  localStorage.clear()
})

/** `listed`, as the store holds a plugin that is off or blocked. */
const withRecord = (id: string, enabled: boolean, more: object = {}): Listed => {
  const row = listed(id, enabled)
  return { ...row, ...more } as Listed
}

/** The stand-in installer with a `setEnabled` that changes the store. */
function installer(options: FakeOptions = {}) {
  const fake = settingsInstaller(options)
  let rows = options.rows ?? []
  const setEnabled = vi.fn(async (id: string, on: boolean, _shown?: string): Promise<string[]> => {
    rows = rows.map((r) =>
      r.kind === 'installed' && r.installed.id === id ? { ...r, installed: { ...r.installed, enabled: on } } : r,
    )
    fake.set(rows)
    return []
  })
  Object.assign(fake.inst, { setEnabled })
  return { ...fake, setEnabled }
}

function page(fake: ReturnType<typeof installer>) {
  const onManage = vi.fn()
  const view = render(<PluginsSettingsPage installer={fake.inst} onManage={onManage} />)
  return { ...view, onManage }
}

const root = () => document.querySelector<HTMLElement>('[data-plugins-settings]')!
const pluginSwitch = (id: string) => screen.findByRole('switch', { name: `Name of ${id}` })
const cardOf = (el: Element) => el.closest<HTMLElement>('.hws-card')!

describe('Settings > Plugins on the page', () => {
  it('1: shows "Loading…" until the list answers, then the count', async () => {
    let answer!: (rows: Listed[]) => void
    page(installer({ list: () => new Promise<Listed[]>((resolve) => (answer = resolve)) }))
    expect(screen.getByText('Loading…')).toBeInTheDocument()
    expect(screen.queryByRole('switch')).toBeNull()
    await act(async () => answer([listed('a')]))
    expect(await screen.findByText('1 plugin installed')).toBeInTheDocument()
    expect(screen.queryByText('Loading…')).toBeNull()
  })

  it('marks itself as loading until the list answers, so the Mac window holds its height', async () => {
    let answer!: (rows: Listed[]) => void
    page(installer({ list: () => new Promise<Listed[]>((resolve) => (answer = resolve)) }))
    expect(root().hasAttribute('data-settings-loading')).toBe(true)
    await act(async () => answer([listed('a')]))
    expect(await screen.findByText('1 plugin installed')).toBeInTheDocument()
    expect(root().hasAttribute('data-settings-loading')).toBe(false)
  })

  it('2: shows "No plugins are installed." and no list for an empty store', async () => {
    page(installer())
    expect(await screen.findByText('No plugins are installed.')).toBeInTheDocument()
    expect(screen.queryByRole('heading', { name: 'Installed plugins' })).toBeNull()
    expect(root().querySelectorAll('.hws-card')).toHaveLength(1)
  })

  it('3: draws one card per plugin with its name, version and source', async () => {
    page(installer({ rows: [listed('a'), listed('b', false)] }))
    expect(await screen.findByText('2 plugins installed')).toBeInTheDocument()
    expect(screen.getByRole('heading', { name: 'Installed plugins' })).toBeInTheDocument()
    for (const id of ['a', 'b']) {
      const card = cardOf(screen.getByText(`Name of ${id}`))
      expect(card).toHaveTextContent('1.0.0 · From file')
    }
    expect(cardOf(screen.getByText('Name of a'))).not.toBe(cardOf(screen.getByText('Name of b')))
    // The summary card and one for each plugin.
    expect(root().querySelectorAll('.hws-card')).toHaveLength(3)
  })

  it('4: each plugin’s switch is a role="switch" named by the plugin', async () => {
    page(installer({ rows: [listed('a'), listed('b', false)] }))
    expect(await pluginSwitch('a')).toHaveAttribute('aria-checked', 'true')
    expect(await pluginSwitch('b')).toHaveAttribute('aria-checked', 'false')
    expect(screen.getAllByRole('switch')).toHaveLength(2)
  })

  it('5: turning a plugin off calls setEnabled(id, false) and the switch follows the store', async () => {
    const fake = installer({ tier: 'web', rows: [listed('a')] })
    page(fake)
    fireEvent.click(await pluginSwitch('a'))
    await waitFor(async () => expect(await pluginSwitch('a')).toHaveAttribute('aria-checked', 'false'))
    expect(fake.setEnabled.mock.calls).toEqual([['a', false]])
  })

  it('6: on the web, turning a plugin on asks first and calls setEnabled only once confirmed', async () => {
    const fake = installer({ tier: 'web', rows: [listed('a', false)] })
    page(fake)
    fireEvent.click(await pluginSwitch('a'))
    expect(await screen.findByRole('dialog', { name: 'Turn on this plugin?' })).toBeInTheDocument()
    expect(fake.setEnabled).not.toHaveBeenCalled()
    expect(await pluginSwitch('a')).toHaveAttribute('aria-checked', 'false')
    fireEvent.click(screen.getByRole('button', { name: 'Turn On' }))
    await waitFor(() => expect(fake.setEnabled).toHaveBeenCalledWith('a', true, expect.any(String)))
    await waitFor(async () => expect(await pluginSwitch('a')).toHaveAttribute('aria-checked', 'true'))
    expect(screen.queryByRole('dialog')).toBeNull()
  })

  it.each(['Tab', 'Shift+Tab'])('6: %s moves between the sheet’s two buttons itself and never leaves it', async (chord) => {
    const fake = installer({ tier: 'web', rows: [listed('a', false)] })
    page(fake)
    fireEvent.click(await pluginSwitch('a'))
    const cancel = await screen.findByRole('button', { name: 'Cancel' })
    const accept = screen.getByRole('button', { name: 'Turn On' })
    expect(document.activeElement).toBe(cancel)
    // jsdom moves no focus on Tab, as Safari moves none to a button.
    const press = () => fireEvent.keyDown(document.activeElement!, { key: 'Tab', shiftKey: chord === 'Shift+Tab' })
    for (const next of [accept, cancel, accept]) {
      expect(press()).toBe(false)
      expect(document.activeElement).toBe(next)
    }
  })

  it('2: a list that cannot be read does not claim there are no plugins', async () => {
    const refusal = new PluginError('store_failed', 'The plugin store could not be read.')
    page(installer({ list: () => Promise.reject(refusal) }))
    expect(await screen.findByRole('alert')).toHaveTextContent(errorText(refusal))
    expect(screen.queryByText('No plugins are installed.')).toBeNull()
    expect(screen.queryByText('Loading…')).toBeNull()
    expect(screen.getByText(INTRO)).toBeInTheDocument()
  })

  it('7: a blocked plugin that is off has a disabled switch and its "Needs …" line', async () => {
    const blocked = withRecord('a', false, { enable_block: { names: ['com.example.base'], wrong_version: [] } })
    page(installer({ rows: [blocked] }))
    const toggle = await pluginSwitch('a')
    expect(toggle).toBeDisabled()
    expect(cardOf(toggle)).toHaveTextContent('Needs com.example.base')
  })

  it('8: an unreadable record gets a card with its reason and no switch', async () => {
    page(installer({ rows: [unreadable('com.example.broken')] }))
    const card = cardOf(await screen.findByText('com.example.broken'))
    expect(card).toHaveTextContent('Hew cannot read this plugin (bad record).')
    expect(screen.queryByRole('switch')).toBeNull()
  })

  it('9: a refused switch shows the reason in an alert and leaves the switch as the store has it', async () => {
    const fake = installer({ tier: 'desktop', rows: [listed('a')] })
    const refusal = new PluginError('store_failed', 'The plugin store could not be written.')
    fake.setEnabled.mockRejectedValueOnce(refusal)
    page(fake)
    fireEvent.click(await pluginSwitch('a'))
    expect(await screen.findByRole('alert')).toHaveTextContent(errorText(refusal))
    expect(await pluginSwitch('a')).toHaveAttribute('aria-checked', 'true')
  })

  it.each([
    [0, null],
    [1, '1 plugin has an update. Choose Manage plugins… to install it.'],
    [3, '3 plugins have updates. Choose Manage plugins… to install them.'],
  ])('10: with %i updates stored, the update bar says so only above zero', async (count, text) => {
    localStorage.setItem(UPDATES_KEY, String(count))
    page(installer({ rows: [listed('a')] }))
    await screen.findByText('1 plugin installed')
    if (text === null) expect(screen.queryByText(/Choose Manage plugins…/)).toBeNull()
    else expect(screen.getByText(text)).toHaveAttribute('role', 'status')
  })

  it('11: Developer mode is on the desktop only, and a declined prompt leaves it off without an alert', async () => {
    page(installer({ tier: 'web', rows: [listed('a')] }))
    await screen.findByText('1 plugin installed')
    expect(screen.queryByRole('switch', { name: 'Developer mode' })).toBeNull()
    expect(screen.queryByRole('heading', { name: 'For plugin authors' })).toBeNull()
    cleanup()

    const fake = installer({ tier: 'desktop' })
    fake.next.setDevMode = () =>
      Promise.reject(new PluginError('developer_mode_declined', 'Developer mode was not turned on.'))
    page(fake)
    const dev = await screen.findByRole('switch', { name: 'Developer mode' })
    expect(screen.getByRole('heading', { name: 'For plugin authors' })).toBeInTheDocument()
    expect(dev).toHaveAttribute('data-settings-part', 'developer-mode')
    await waitFor(() => expect(dev).toBeEnabled())
    fireEvent.click(dev)
    await waitFor(() => expect(fake.count('devMode')).toBeGreaterThan(1))
    expect(fake.calls).toContain('setDevMode:true')
    expect(dev).toHaveAttribute('aria-checked', 'false')
    expect(screen.queryByRole('alert')).toBeNull()
  })

  it('12: Manage plugins… calls onManage', async () => {
    const { onManage } = page(installer())
    const manage = screen.getByRole('button', { name: 'Manage plugins…' })
    expect(manage).toHaveAttribute('data-settings-part', 'manage')
    fireEvent.click(manage)
    expect(onManage).toHaveBeenCalledTimes(1)
  })

  it('13: the root carries data-plugins-settings and uses the page’s cards and switches, no inline-styled box', async () => {
    page(installer({ tier: 'desktop', rows: [listed('a')] }))
    await pluginSwitch('a')
    await screen.findByRole('switch', { name: 'Developer mode' })
    expect(root()).not.toBeNull()
    expect(root().querySelectorAll('.hws-card').length).toBe(3)
    for (const toggle of screen.getAllByRole('switch')) expect(toggle).toHaveClass('hws-switch')
    expect(root().querySelector('input[type="checkbox"]')).toBeNull()
    expect(root().hasAttribute('style')).toBe(false)
    expect(root().querySelectorAll('[style]:not(img)')).toHaveLength(0)
  })
})
