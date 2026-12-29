// @vitest-environment jsdom
/**
 * The Windows (Fluent) Settings page is the only Settings surface there: it
 * carries the Preview switches, of which Plugins is none, the slim
 * Plugins section (docs/design/plugins/LIBRARY-PLUGINS-SIDE.md D20), and
 * every sheet Hew draws for a plugin stands above it.
 */

import { i18n } from '@lingui/core'
import { act, cleanup, fireEvent, render, screen, waitFor, within } from '@testing-library/react'
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest'
import { CHECK_SOURCES_HELP } from '../settings/checkSources'
import { FluentSettingsPage } from '../settings/FluentSettingsPage'
import { setBusy } from '../api/busyState'
import { BusyNotice } from '../panels/BusyNotice'
import { AskSheet } from './AskSheet'
import { ConsentSheet } from './ConsentSheet'
import { DevRequestNotice } from './DevRequestNotice'
import { OpenUrlSheet } from './OpenUrlSheet'
import { CHECK_LABEL, DEV_NOTE, INTRO, listed, settingsInstaller, type FakeOptions } from './settingsPluginsKit'
import type { ConsentPayload, PluginInstaller } from './types'
import { previewBuild } from '../preview/build'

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

describe('the Fluent Settings page', () => {
  it('has no Plugins switch among the Preview ones, and the Plugins section', async () => {
    render(<FluentSettingsPage onBack={() => {}} />)
    const page = screen.getByRole('dialog', { name: 'Settings' })
    // A production build has no Preview section at all.
    expect(within(page).queryByText('Preview') !== null).toBe(previewBuild)
    expect(page.querySelector('[data-preview-switch="plugins"]')).toBeNull()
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
    const page = render(<FluentSettingsPage onBack={() => {}} />)
    const over = render(sheet())
    expect(sheetZ()).toBeGreaterThan(pageZ())
    over.unmount()
    page.unmount()
    // Open already when the page appears.
    render(sheet())
    await act(async () => {
      render(<FluentSettingsPage onBack={() => {}} />)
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
    const page = render(<FluentSettingsPage onBack={() => {}} />)
    const card = render(<DevRequestNotice installer={installer} placement="window" />)
    await screen.findByRole('region', { name: 'Request to load a plugin' })
    expect(cardZ()).toBeGreaterThan(pageZ())
    page.unmount()
    card.unmount()
    // The card is up already when Settings opens.
    render(<DevRequestNotice installer={installer} placement="window" />)
    await screen.findByRole('region', { name: 'Request to load a plugin' })
    await act(async () => {
      render(<FluentSettingsPage onBack={() => {}} />)
    })
    expect(cardZ()).toBeGreaterThan(pageZ())
  })

  it('keeps the busy notice above a sheet over the page, so a running command can still be cancelled (R38)', async () => {
    const cancel = vi.fn()
    render(<FluentSettingsPage onBack={() => {}} />)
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

describe('the Plugins section of the Fluent Settings page', () => {
  afterEach(() => {
    seam.inst = null
    localStorage.clear()
  })

  /** The page loaded fresh. */
  async function open(options: FakeOptions) {
    const fake = settingsInstaller(options)
    seam.inst = fake.inst
    vi.resetModules()
    const { FluentSettingsPage: Page } = await import('../settings/FluentSettingsPage')
    // The section is a lazy chunk; its first evaluation is not part of the wait.
    await import('./PluginsSettings')
    render(<Page onBack={() => {}} />)
    // Mounting the whole page and querying it by role is CPU work, several
    // seconds of it on a busy machine: more than the default wait.
    await screen.findByRole('button', { name: 'Manage plugins…' }, { timeout: 15_000 })
    return { ...fake, page: screen.getByRole('dialog', { name: 'Settings' }) }
  }

  it('has one check switch on the page, in the Library card, and a Plugins section of intro, summary and Manage plugins…', async () => {
    const p = await open({ rows: [listed('com.example.one'), listed('com.example.two', false)] })
    await waitFor(() => expect(p.page.textContent).toContain('2 plugins installed'))
    const section = p.page.querySelector<HTMLElement>('[data-plugins-settings]')!
    expect(within(section).getByText(INTRO)).toBeInTheDocument()
    expect(section.textContent).toContain('2 plugins installed')
    expect(section.textContent).toMatch(/1 turned on · 0 updates/)
    expect(within(section).getByRole('button', { name: 'Manage plugins…' })).toBeInTheDocument()

    const switches = within(p.page).getAllByRole('switch', { name: CHECK_LABEL })
    expect(switches).toHaveLength(1)
    expect(switches[0]).toBeChecked()
    expect(section.contains(switches[0])).toBe(false)
    expect(section.textContent).not.toContain(CHECK_LABEL)
    // The card: its title and help beside the control.
    const card = switches[0].parentElement!.parentElement!
    expect(card.textContent).toContain(CHECK_LABEL)
    expect(card.textContent).toContain(i18n._(CHECK_SOURCES_HELP))

    expect(within(p.page).queryByRole('switch', { name: 'Developer mode' })).toBeNull()
    expect(p.page.querySelector('[data-plugin-row]')).toBeNull()
    expect(within(p.page).queryByRole('button', { name: 'Install…' })).toBeNull()
    expect(p.calls).toEqual(['list'])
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
