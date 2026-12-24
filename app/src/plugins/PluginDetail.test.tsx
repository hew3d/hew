/* oxlint-disable lingui/no-unlocalized-strings -- test data. */
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest'
import { cleanup, fireEvent, render, screen } from '@testing-library/react'
import { i18n } from '@lingui/core'
import { msg } from '@lingui/core/macro'
import { activateLocale } from '../i18n/activate'
import { requiresPreview } from '../test/requiresPreview'
import type { PluginLang } from './contributionView'
import type { PaneData } from './paneData'
import { PluginDetail } from './PluginDetail'
import type { Installed, Listed, PluginInstaller } from './types'

beforeEach((ctx) => requiresPreview(ctx, 'plugins'))
afterEach(cleanup)

const ID = 'com.example.one'
const installed: Installed = {
  schema: 1,
  id: ID,
  version: '1.0.0',
  source: { kind: 'file', name: 'x.hewplugin' },
  installed_at_ms: 1,
  grant: [],
  optional_granted: [],
  enabled: true,
  startup_allowed: false,
  data_version: 1,
  signer: null,
}
const row = {
  kind: 'installed',
  installed,
  manifest: { id: ID, name: { $t: 'name' }, version: '1.0.0', permissions: [], optionalPermissions: [] },
  previous_version: null,
} as Extract<Listed, { kind: 'installed' }>

const data: PaneData = {
  tier: 'web',
  hostStates: () => ({}),
  onState: () => () => {},
  console: async () => [],
  onConsole: () => () => {},
  activity: async () => [],
  onActivity: () => () => {},
}
const installer = { tier: 'web', list: vi.fn(async () => [row]) } as unknown as PluginInstaller

const German: PluginLang = { chain: ['de'], lookup: (key) => (key === 'name' ? 'Massband' : null) }

function show(lang?: PluginLang) {
  return render(<PluginDetail row={row} installer={installer} lang={lang} data={data} run={null} onClose={() => {}} onChanged={async () => {}} />)
}

describe('PluginDetail names the plugin in its language (M5 Q2)', () => {
  it('shows a { $t } name from the language it is given', () => {
    show(German)
    expect(screen.getByText('Massband')).toBeInTheDocument()
    expect(screen.getByRole('region', { name: 'Details of Massband' })).toBeInTheDocument()
  })

  it('shows the id when it has no language', () => {
    show()
    expect(screen.getByRole('region', { name: `Details of ${ID}` })).toBeInTheDocument()
  })
})

describe('the Activity tab reads times in the app language (T2)', () => {
  const AT = Date.UTC(2026, 11, 23, 14, 11, 30)
  beforeEach(async () => {
    await activateLocale('de')
  })
  afterEach(async () => {
    await activateLocale('en')
  })

  it('shows each entry time as German reads it', async () => {
    const withActivity: PaneData = { ...data, activity: async () => [{ at: AT, state: 'activated', reason: null }] }
    render(<PluginDetail row={row} installer={installer} data={withActivity} run={null} onClose={() => {}} onChanged={async () => {}} />)
    // The tab's words come from the German catalog too, so look it up as the app does.
    fireEvent.click(screen.getByRole('tab', { name: i18n._(msg`Activity`) }))
    expect(await screen.findByText(new Date(AT).toLocaleTimeString('de'))).toBeInTheDocument()
  })
})
