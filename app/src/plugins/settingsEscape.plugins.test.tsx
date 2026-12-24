// @vitest-environment jsdom
/**
 * Escape inside the Windows (Fluent) Settings page: Settings' own handler
 * is registered first, on the window, in the capture phase, so it sees
 * Escape before any plugin sheet does. Every plugin sheet is a dialog, so
 * Settings leaves Escape to it (`settingsEscape.ts`). The slim Plugins
 * section itself owns no Escape.
 */

import { act, cleanup, render, screen } from '@testing-library/react'
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest'
import { requiresPreview } from '../test/requiresPreview'
import { FluentSettingsPage } from '../settings/FluentSettingsPage'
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

describe('Escape in the Fluent Settings page with a plugin sheet open', () => {
  beforeEach((ctx) => requiresPreview(ctx, 'plugins'))
  afterEach(() => {
    document.body.innerHTML = ''
  })

  it('cancels the sheet and leaves Settings open; the next Escape closes Settings', () => {
    const onBack = vi.fn()
    const onCancel = vi.fn()
    const settings = render(<FluentSettingsPage onBack={onBack} />)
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
    render(<FluentSettingsPage onBack={onBack} />)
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

describe('Escape in the Fluent Settings page with nothing open over it', () => {
  afterEach(() => {
    document.body.innerHTML = ''
  })

  it('closes Settings on the first Escape, as on main (no plugin sheet)', () => {
    const onBack = vi.fn()
    render(<FluentSettingsPage onBack={onBack} />)
    escape()
    expect(onBack).toHaveBeenCalledTimes(1)
  })
})

describe('Escape in the Fluent Settings page on the Plugins section', () => {
  beforeEach((ctx) => requiresPreview(ctx, 'plugins'))
  afterEach(() => {
    cleanup()
    seam.inst = null
    localStorage.clear()
    document.body.innerHTML = ''
  })

  it('closes Settings on the first Escape, with a switch of the section focused', async () => {
    seam.inst = settingsInstaller({ tier: 'desktop', rows: [listed('com.example.one')] }).inst
    vi.resetModules()
    localStorage.setItem('hew.settings.preview', JSON.stringify({ off: [], on: ['plugins'] }))
    const { FluentSettingsPage: Page } = await import('../settings/FluentSettingsPage')
    // The section is a lazy chunk. Load it before the page renders, so the
    // wait below covers the section's mount and not the first evaluation of
    // its modules, which takes seconds on a busy machine.
    await import('./PluginsSettings')
    const onBack = vi.fn()
    render(<Page onBack={onBack} />)
    // Mounting the whole page and querying it by role is CPU work, several
    // seconds of it on a busy machine: more than the default wait.
    await screen.findByRole('button', { name: 'Manage plugins…' }, { timeout: 15_000 })
    const sw = screen.getByRole('switch', { name: 'Developer mode' })
    act(() => sw.focus())
    escape()
    expect(onBack).toHaveBeenCalledTimes(1)
  })
})
