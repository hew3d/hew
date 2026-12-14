// @vitest-environment jsdom
/**
 * The Windows (Fluent) Settings page is the only Settings surface there: it
 * carries the Preview switches, which are how Plugins is turned on, the slim
 * Plugins section (docs/design/plugins/LIBRARY-PLUGINS-SIDE.md D20), and
 * every sheet Hew draws for a plugin stands above it.
 */

import { act, cleanup, fireEvent, render, screen, waitFor, within } from '@testing-library/react'
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest'
import { requiresPreview } from '../test/requiresPreview'
import { FluentSettingsPage } from '../settings/FluentSettingsPage'
import { setBusy } from '../api/busyState'
import { BusyNotice } from '../panels/BusyNotice'
import { AskSheet } from './AskSheet'
import { ConsentSheet } from './ConsentSheet'
import { OpenUrlSheet } from './OpenUrlSheet'
import { CHECK_LABEL, DEV_NOTE, INTRO, listed, settingsInstaller, type FakeOptions } from './settingsPluginsKit'
import type { ConsentPayload } from './types'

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

beforeEach((ctx) => requiresPreview(ctx, 'plugins'))
afterEach(() => {
  cleanup()
  document.body.innerHTML = ''
})

describe('the Fluent Settings page', () => {
  it('has the Preview switches, the Plugins one among them', () => {
    render(<FluentSettingsPage onBack={() => {}} />)
    const page = screen.getByRole('dialog', { name: 'Settings' })
    const plugins = page.querySelector<HTMLInputElement>('[data-preview-switch="plugins"]')
    expect(plugins).not.toBeNull()
    const before = plugins!.checked
    fireEvent.click(plugins!)
    expect(plugins!.checked).toBe(!before)
    fireEvent.click(plugins!)
    expect(within(page).getByText('Preview')).toBeInTheDocument()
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

  /** The page loaded with the switch on: the wall reads it once, at load. */
  async function open(options: FakeOptions) {
    const fake = settingsInstaller(options)
    seam.inst = fake.inst
    vi.resetModules()
    localStorage.setItem('hew.settings.preview', JSON.stringify({ off: [], on: ['plugins'] }))
    const { FluentSettingsPage: Page } = await import('../settings/FluentSettingsPage')
    render(<Page onBack={() => {}} />)
    await screen.findByRole('button', { name: 'Manage plugins…' })
    return { ...fake, page: screen.getByRole('dialog', { name: 'Settings' }) }
  }

  it('has the intro, the summary, Manage plugins… and the check switch, and no cards', async () => {
    const p = await open({ rows: [listed('com.example.one'), listed('com.example.two', false)] })
    await waitFor(() => expect(p.page.textContent).toContain('2 plugins installed'))
    expect(p.page.textContent).toMatch(/1 turned on · 0 updates/)
    expect(within(p.page).getByText(INTRO)).toBeInTheDocument()
    expect(within(p.page).getByRole('switch', { name: CHECK_LABEL })).toBeChecked()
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
