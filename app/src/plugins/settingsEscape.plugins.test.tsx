// @vitest-environment jsdom
/**
 * Escape inside the Settings page: Settings' own handler
 * is registered first, on the window, in the capture phase, so it sees
 * Escape before any plugin sheet does. Every plugin sheet is a dialog, so
 * Settings leaves Escape to it (`settingsEscape.ts`). The slim Plugins
 * section itself owns no Escape.
 */

import { act, cleanup, fireEvent, render, screen } from '@testing-library/react'
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest'
import { SettingsPage } from '../settings/page/SettingsPage'
import { ConsentSheet } from './ConsentSheet'
import { listed, settingsInstaller } from './settingsPluginsKit'
import type { ConsentPayload } from './types'

const consent: ConsentPayload = {
  id: 'com.example.x',
  name: 'Parts Lister',
  version: '1.2.0',
  permissions: [],
  optional: [],
  warnings: [],
  on_startup: false,
  activation_reason: null,
  signer: null,
  unsigned: true,
  source: { kind: 'file', name: 'parts.hewplugin' },
  replaces: null,
  update: null,
}

const actions = { openLibrary() {}, managePlugins() {}, reportBug() {}, sentReports() {}, openHelp() {} }

const seam = vi.hoisted(() => ({ inst: null as unknown }))
vi.mock('./installer', async (importOriginal) => {
  const actual = await importOriginal<typeof import('./installer')>()
  return { ...actual, pluginInstaller: () => seam.inst ?? actual.pluginInstaller() }
})

const escape = (): void => {
  act(() => {
    ;(document.activeElement ?? document.body).dispatchEvent(new KeyboardEvent('keydown', { key: 'Escape', bubbles: true, cancelable: true }))
  })
}

describe('Escape in the Settings page with a plugin sheet open', () => {
  afterEach(() => {
    document.body.innerHTML = ''
  })

  it('cancels the sheet and leaves Settings open; the next Escape closes Settings', () => {
    const onBack = vi.fn()
    const onCancel = vi.fn()
    const settings = render(<SettingsPage onClose={onBack} actions={actions} />)
    const sheet = render(<ConsentSheet consent={consent} onInstall={() => {}} onCancel={onCancel} />)
    escape()
    expect(onCancel).toHaveBeenCalledTimes(1)
    expect(onBack).not.toHaveBeenCalled()
    sheet.unmount()
    escape()
    expect(onBack).toHaveBeenCalledTimes(1)
    settings.unmount()
  })

  it('leaves Escape to a part of Settings marked as owning it', () => {
    const onBack = vi.fn()
    render(<SettingsPage onClose={onBack} actions={actions} />)
    const page = document.createElement('div')
    page.setAttribute('data-settings-escape-child', '')
    document.body.appendChild(page)
    escape()
    expect(onBack).not.toHaveBeenCalled()
    page.remove()
    escape()
    expect(onBack).toHaveBeenCalledTimes(1)
  })
})

describe('Escape in the Settings page with nothing open over it', () => {
  afterEach(() => {
    document.body.innerHTML = ''
  })

  it('closes Settings on the first Escape, as on main (no plugin sheet)', () => {
    const onBack = vi.fn()
    render(<SettingsPage onClose={onBack} actions={actions} />)
    escape()
    expect(onBack).toHaveBeenCalledTimes(1)
  })
})

describe('Escape in the Settings page on the Plugins page', () => {
  afterEach(() => {
    cleanup()
    seam.inst = null
    localStorage.clear()
    document.body.innerHTML = ''
  })

  it('closes Settings on the first Escape, with a switch of the section focused', async () => {
    seam.inst = settingsInstaller({ tier: 'desktop', rows: [listed('com.example.one')] }).inst
    vi.resetModules()
    const { SettingsPage: Page } = await import('../settings/page/SettingsPage')
    // The section is a lazy chunk. Load it before the page renders, so the
    // wait below covers the section's mount and not the first evaluation of
    // its modules, which takes seconds on a busy machine.
    await import('./PluginsSettingsPage')
    const onBack = vi.fn()
    render(<Page onClose={onBack} actions={actions} />)
    fireEvent.click(document.getElementById('settings-nav-plugins')!)
    // Mounting the whole page and querying it by role is CPU work, several
    // seconds of it on a busy machine: more than the default wait.
    await screen.findByRole('button', { name: 'Manage plugins…' }, { timeout: 15_000 })
    const sw = screen.getByRole('switch', { name: 'Developer mode' })
    act(() => sw.focus())
    escape()
    expect(onBack).toHaveBeenCalledTimes(1)
  })
})
