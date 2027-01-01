// @vitest-environment jsdom
/**
 * The Settings page on Windows, Linux and web: its Advanced page carries the
 * Preview switches, of which Plugins is none, the Plugins page is the slim
 * Plugins section (docs/design/plugins/LIBRARY-PLUGINS-SIDE.md D20), and
 * every sheet Hew draws for a plugin stands above it.
 */

import { i18n } from '@lingui/core'
import { act, cleanup, fireEvent, render, screen, waitFor, within } from '@testing-library/react'
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest'
import { CHECK_SOURCES_HELP } from '../settings/checkSources'
import { SettingsPage } from '../settings/page/SettingsPage'
import { setBusy } from '../api/busyState'
import { BusyNotice } from '../panels/BusyNotice'
import { AskSheet } from './AskSheet'
import { ConsentSheet } from './ConsentSheet'
import { DevRequestNotice } from './DevRequestNotice'
import { OpenUrlSheet } from './OpenUrlSheet'
import { CHECK_LABEL, DEV_NOTE, INTRO, listed, settingsInstaller, type FakeOptions } from './settingsPluginsKit'
import type { ConsentPayload, PluginInstaller } from './types'
import { previewBuild } from '../preview/build'

const actions = { openLibrary() {}, managePlugins() {}, reportBug() {}, sentReports() {}, openHelp() {} }
const settingsPage = () => <SettingsPage onClose={() => {}} actions={actions} />
const goTo = (id: string) => fireEvent.click(document.getElementById(`settings-nav-${id}`)!)

const seam = vi.hoisted(() => ({ inst: null as unknown }))
vi.mock('./installer', async (importOriginal) => {
  const actual = await importOriginal<typeof import('./installer')>()
  return { ...actual, pluginInstaller: () => seam.inst ?? actual.pluginInstaller() }
})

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

afterEach(() => {
  cleanup()
  document.body.innerHTML = ''
})

describe('the Settings page', () => {
  it('has no Plugins switch among the Preview ones, and the Plugins page', async () => {
    render(settingsPage())
    const page = screen.getByRole('dialog', { name: 'Settings' })
    goTo('advanced')
    // A production build has no Preview features section at all.
    expect(within(page).queryByRole('heading', { name: 'Preview features' }) !== null).toBe(previewBuild)
    expect(page.querySelector('[data-preview-switch="plugins"]')).toBeNull()
    goTo('plugins')
    await waitFor(() => expect(page.querySelector('[data-plugins-settings]')).not.toBeNull(), { timeout: 5000 })
  })

  const sheets: [string, () => React.ReactElement][] = [
    ['the consent sheet', () => <ConsentSheet consent={consent} onInstall={() => {}} onCancel={() => {}} />],
    [
      'the form sheet',
      () => <AskSheet pluginName="P" title="T" fields={[]} lengths={{ format: String, parse: Number }} onSubmit={() => {}} onCancel={() => {}} />,
    ],
    ['the web page sheet', () => <OpenUrlSheet pluginName="P" url="https://example.com/" onOpen={() => {}} onCancel={() => {}} />],
  ]

  /** The `z-index` of the fixed layer a sheet is drawn in. */
  const layerOf = (el: Element): number => {
    for (let at: Element | null = el; at !== null; at = at.parentElement) {
      const style = (at as HTMLElement).style
      if (style.position === 'fixed') return Number(style.zIndex)
    }
    throw new Error('no fixed layer')
  }
  const sheetZ = (): number => layerOf(document.querySelector('[data-plugin-sheet]')!)
  const pageZ = (): number => layerOf(screen.getByRole('dialog', { name: 'Settings' }))

  it.each(sheets)('stands under %s, and the sheet keeps its own layer elsewhere', async (_name, sheet) => {
    // Alone: below Hew's own dialogs, as ever.
    const alone = render(sheet())
    expect(sheetZ()).toBeLessThan(2000)
    alone.unmount()
    // Opened over the page.
    const page = render(settingsPage())
    const over = render(sheet())
    expect(sheetZ()).toBeGreaterThan(pageZ())
    expect(sheetZ()).toBeLessThan(2000)
    over.unmount()
    page.unmount()
    // Open already when the page appears.
    render(sheet())
    await act(async () => {
      render(settingsPage())
    })
    expect(sheetZ()).toBeGreaterThan(pageZ())
  })

  it('stands under the card for a request to load a plugin from a folder (hew-cli plugin dev --live)', async () => {
    const installer = {
      tier: 'desktop',
      devRequest: async () => ({ id: 'a'.repeat(32), path: '/home/me/asked' }),
      onChanged: () => () => {},
    } as unknown as PluginInstaller
    const cardZ = (): number => layerOf(document.querySelector('[data-plugin-dev-request]')!)
    // Settings is open when the request arrives.
    const page = render(settingsPage())
    const card = render(<DevRequestNotice installer={installer} placement="window" />)
    await screen.findByRole('region', { name: 'Request to load a plugin' })
    expect(cardZ()).toBeGreaterThan(pageZ())
    // Below Hew's own dialogs.
    expect(cardZ()).toBeLessThan(2000)
    page.unmount()
    card.unmount()
    // The card is up already when Settings opens.
    render(<DevRequestNotice installer={installer} placement="window" />)
    await screen.findByRole('region', { name: 'Request to load a plugin' })
    await act(async () => {
      render(settingsPage())
    })
    expect(cardZ()).toBeGreaterThan(pageZ())
    expect(cardZ()).toBeLessThan(2000)
  })

  it('keeps the busy notice above a sheet over the page, so a running command can still be cancelled (R38)', async () => {
    const cancel = vi.fn()
    render(settingsPage())
    render(<OpenUrlSheet pluginName="P" url="https://example.com/" onOpen={() => {}} onCancel={() => {}} />)
    vi.useFakeTimers()
    try {
      render(<BusyNotice />)
      act(() => setBusy({ plugin: 'com.example.parts', pluginName: null, label: null, startedAt: performance.now(), cancel }))
      act(() => {
        vi.advanceTimersByTime(300)
      })
      const notice = screen.getByTestId('busy-notice')
      expect(Number(notice.style.zIndex)).toBeGreaterThan(sheetZ())
      expect(Number(notice.style.zIndex)).toBeGreaterThan(pageZ())
    } finally {
      act(() => setBusy(null))
      vi.useRealTimers()
    }
  })
})

describe('the Plugins page', () => {
  afterEach(() => {
    seam.inst = null
    localStorage.clear()
  })

  /** The page loaded fresh. */
  async function open(options: FakeOptions) {
    const fake = settingsInstaller(options)
    seam.inst = fake.inst
    vi.resetModules()
    const { SettingsPage: Page } = await import('../settings/page/SettingsPage')
    // The section is a lazy chunk; its first evaluation is not part of the wait.
    await import('./PluginsSettingsPage')
    render(<Page onClose={() => {}} actions={actions} />)
    goTo('plugins')
    // Mounting the whole page and querying it by role is CPU work, several
    // seconds of it on a busy machine: more than the default wait.
    await screen.findByRole('button', { name: 'Manage plugins…' }, { timeout: 15_000 })
    return { ...fake, page: screen.getByRole('dialog', { name: 'Settings' }) }
  }

  it('is the intro, a switch per plugin and Manage plugins…, with the one check switch on Library', async () => {
    const p = await open({ rows: [listed('com.example.one'), listed('com.example.two', false)] })
    await waitFor(() => expect(p.page.textContent).toContain('2 plugins installed'))
    const section = p.page.querySelector<HTMLElement>('[data-plugins-settings]')!
    expect(within(section).getByText(INTRO)).toBeInTheDocument()
    expect(within(section).getAllByRole('switch')).toHaveLength(2)
    expect(within(section).getByRole('button', { name: 'Manage plugins…' })).toBeInTheDocument()
    expect(within(p.page).queryByRole('switch', { name: CHECK_LABEL })).toBeNull()
    expect(section.textContent).not.toContain(CHECK_LABEL)
    expect(within(p.page).queryByRole('switch', { name: 'Developer mode' })).toBeNull()
    expect(p.page.querySelector('[data-plugin-row]')).toBeNull()
    expect(within(p.page).queryByRole('button', { name: 'Install…' })).toBeNull()
    // The rows read the store and the cached plugin list; nothing is fetched.
    expect(p.calls).toContain('list')
    expect(p.calls).not.toContain('indexRefresh')

    goTo('library')
    const card = p.page.querySelector<HTMLElement>('[data-settings-item="library-check-sources"]')!
    expect(within(card).getByRole('switch', { name: CHECK_LABEL })).toBeChecked()
    expect(card.textContent).toContain(i18n._(CHECK_SOURCES_HELP))
  })

  it('has the Developer mode switch and its note on the desktop', async () => {
    const p = await open({ tier: 'desktop', devMode: true })
    const sw = within(p.page).getByRole('switch', { name: 'Developer mode' })
    await waitFor(() => expect(sw).toBeChecked())
    expect(within(p.page).getByText(DEV_NOTE)).toBeInTheDocument()
    fireEvent.click(sw)
    await waitFor(() => expect(sw).not.toBeChecked())
    expect(p.calls).toContain('setDevMode:false')
  })
})
