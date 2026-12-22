// @vitest-environment jsdom
/* oxlint-disable lingui/no-unlocalized-strings -- test data and the sheet's English copy. */
// Shop Mode opens no plugin windows, so nothing there warns about them, in a
// browser where the editor would.

import { createRef } from 'react'
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest'
import { cleanup, fireEvent, render, screen, waitFor, within } from '@testing-library/react'
import { requiresPreview } from '../test/requiresPreview'
import { indexView, installedRecord, installedRow, listedPlugin, offer } from './indexViewKit'
import { ShopPluginManager } from './ShopPluginManager'
import type { ConsentPayload, Listed, PluginInstaller } from './types'
import { ANY_WARNING } from './windowWarningTestKit'

beforeEach((ctx) => requiresPreview(ctx, 'plugins'))
beforeEach(() => {
  localStorage.clear()
  vi.stubGlobal('chrome', {})
})
afterEach(() => {
  cleanup()
  vi.restoreAllMocks()
  vi.unstubAllGlobals()
  localStorage.clear()
})

const ONE = 'com.example.one'
const TWO = 'com.example.two'
const WINDOWS = { windows: [{ id: 'main', title: 'Main', html: 'window.html' }] }

const consent: ConsentPayload = {
  id: TWO,
  name: 'Beta',
  version: '1.2.0',
  permissions: [],
  optional: [],
  warnings: ['window_can_send'],
  on_startup: false,
  shows_windows: true,
  activation_reason: null,
  signer: null,
  unsigned: false,
  source: { kind: 'index', id: TWO, url: 'github:acme/tools' },
  listed: 'github:acme/tools',
  replaces: null,
  update: null,
}

function fake(): PluginInstaller {
  const row = installedRow(ONE, 'Alpha', { enabled: false }) as Extract<Listed, { kind: 'installed' }>
  const rows: Listed[] = [{ ...row, manifest: { ...row.manifest, contributes: WINDOWS } }]
  const view = indexView({
    plugins: [listedPlugin(TWO, 'Beta', { shop: true, warnings: ['window_can_send'], offer: offer('install', { version: '1.2.0' }) })],
  })
  return {
    tier: 'web',
    list: async () => rows,
    setEnabled: async () => [],
    uninstall: async () => undefined,
    rollback: async (id: string) => installedRecord(id),
    commit: async () => null,
    iconUrl: async () => null,
    onChanged: () => () => undefined,
    indexView: async () => view,
    indexRefresh: async () => view,
    indexIcon: async () => null,
    stageIndex: async () => ({ token: 'tok', consent }),
  } as unknown as PluginInstaller
}

async function open(): Promise<HTMLElement> {
  render(<ShopPluginManager orientation="portrait" containerRef={createRef<HTMLDivElement>()} onClose={() => {}} installer={fake()} />)
  await waitFor(() => expect(document.querySelector(`[data-plugin-listed="${TWO}"]`)).not.toBeNull())
  await waitFor(() => expect(document.querySelector(`[data-plugin-row="${ONE}"]`)).not.toBeNull())
  return document.body
}

describe("Shop Mode's Plugins sheet shows no window warning", () => {
  it('on its installed cards and listed rows', async () => {
    expect((await open()).textContent).not.toMatch(ANY_WARNING)
  })

  it('on the install sheet', async () => {
    await open()
    const listed = document.querySelector<HTMLElement>(`[data-plugin-listed="${TWO}"]`)!
    fireEvent.click(within(listed).getByRole('button', { name: 'Install' }))
    const dialog = await screen.findByRole('dialog', { name: 'Install Beta?' })
    expect(dialog.textContent).not.toMatch(ANY_WARNING)
  })

  it('on "Turn on this plugin?"', async () => {
    await open()
    const installed = document.querySelector<HTMLElement>(`[data-plugin-row="${ONE}"]`)!
    fireEvent.click(within(installed).getByRole('switch'))
    const dialog = await screen.findByRole('dialog', { name: 'Turn on this plugin?' })
    expect(dialog.textContent).not.toMatch(ANY_WARNING)
  })
})
