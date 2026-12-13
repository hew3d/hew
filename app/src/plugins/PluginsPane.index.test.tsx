// The plugin list in Settings > Plugins: INDEX-PLAN I42, I49 to I52, I56.

import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest'
import { act, cleanup, fireEvent, render, screen, waitFor, within } from '@testing-library/react'
import * as LogStore from '../log/LogStore'
import { requiresPreview } from '../test/requiresPreview'
import { getCheckSources, setCheckSources } from '../settings/checkSources'
import { ConsentSheet } from './ConsentSheet'
import { installedRecord, installedRow, indexView, listedPlugin, MINUTE, offer } from './indexViewKit'
import { permissionText } from './permissionCopy'
import { PluginError } from './pluginError'
import { PluginsPane } from './PluginsPane'
import type { ConsentPayload, IndexOffer, IndexView, Installed, Listed, PendingView, PluginInstaller } from './types'

beforeEach((ctx) => requiresPreview(ctx, 'plugins'))
beforeEach(() => LogStore.clear())
beforeEach(() => localStorage.clear())
afterEach(() => {
  cleanup()
  vi.restoreAllMocks()
  localStorage.clear()
})

const SWITCH = 'Check the plugin list when Hew starts and when you open this page'
const LISTED = /From the Hew plugin list\. Published at:?\s*github:acme\/tools/
const START_CHECK = 'Hew checks the plugin list when it starts. You can turn that off in Settings > Plugins.'
const OFF_LINE = 'This copy of Hew does not reach the plugin list. Install from a file.'
const OLD = () => Date.now() - 11 * MINUTE

function consent(over: Partial<ConsentPayload> = {}): ConsentPayload {
  return {
    id: 'com.example.alpha',
    name: 'Alpha',
    version: '1.2.0',
    permissions: [{ name: 'model.read', text: '' }],
    optional: [],
    warnings: [],
    on_startup: false,
    activation_reason: null,
    signer: null,
    unsigned: false,
    source: { kind: 'index', id: 'com.example.alpha', url: 'github:acme/tools' },
    listed: 'github:acme/tools',
    replaces: null,
    update: null,
    ...over,
  }
}

function fake(initial: { rows?: Listed[]; view?: IndexView; tier?: 'desktop' | 'web' } = {}) {
  let rows = initial.rows ?? []
  let current = initial.view ?? indexView()
  const listeners = new Set<() => void>()
  const inst = {
    tier: initial.tier ?? 'web',
    list: vi.fn(async () => rows),
    pickAndStage: vi.fn(async (): Promise<PendingView | null> => null),
    stageFile: vi.fn(async (): Promise<PendingView> => ({ token: 'tok', consent: consent() })),
    commit: vi.fn(async (_t: string, accept: boolean): Promise<Installed | null> => (accept ? installedRecord('com.example.alpha') : null)),
    setEnabled: vi.fn(async (_id: string, _on: boolean): Promise<string[]> => []),
    uninstall: vi.fn(async (_id: string) => undefined),
    rollback: vi.fn(async (id: string) => installedRecord(id)),
    setGrant: vi.fn(async (id: string) => installedRecord(id)),
    iconUrl: vi.fn(async (): Promise<string | null> => null),
    onChanged: vi.fn((fn: () => void) => {
      listeners.add(fn)
      return () => void listeners.delete(fn)
    }),
    indexView: vi.fn(async () => current),
    indexRefresh: vi.fn(async () => current),
    indexIcon: vi.fn(async (_id: string): Promise<string | null> => null),
    stageIndex: vi.fn(async (_id: string, _version: string): Promise<PendingView> => ({ token: 'tok', consent: consent() })),
  }
  return {
    inst: inst as unknown as PluginInstaller & typeof inst,
    change: (next: { rows?: Listed[]; view?: IndexView }) => {
      rows = next.rows ?? rows
      current = next.view ?? current
      act(() => listeners.forEach((l) => l()))
    },
    setView: (next: IndexView) => (current = next),
  }
}

const section = () => screen.findByRole('region', { name: 'Get plugins' })

async function listedRow(id: string): Promise<HTMLElement> {
  const region = await section()
  return waitFor(() => {
    const row = region.querySelector<HTMLElement>(`[data-plugin-listed="${id}"]`)
    expect(row).not.toBeNull()
    return row!
  })
}

async function card(id: string): Promise<HTMLElement> {
  return waitFor(() => {
    const el = document.querySelector<HTMLElement>(`[data-plugin-row="${id}"]`)
    expect(el).not.toBeNull()
    return el!
  })
}

const ALPHA = 'com.example.alpha'
const alpha = () => listedPlugin(ALPHA, 'Alpha')

describe('Get plugins: one row per listed plugin that is not installed (I49)', () => {
  it('shows name, version, author, description, license and what it can do', async () => {
    const { inst } = fake({
      view: indexView({
        plugins: [
          listedPlugin(ALPHA, 'Alpha', {
            permissions: [{ name: 'model.read', text: 'Read the whole model' }],
            optional: [{ name: 'files', text: 'Pick and save files' }],
            warnings: ['It can change your model.'],
          }),
        ],
      }),
    })
    render(<PluginsPane installer={inst} />)
    const row = await listedRow(ALPHA)
    for (const text of ['Alpha', '1.2.0', 'Alpha Author', 'Alpha does things.', 'MIT']) {
      expect(row).toHaveTextContent(text)
    }
    const details = within(row).getByText('What it can do').closest('details') as HTMLElement
    expect(details).toHaveTextContent('Read the whole model')
    expect(details).toHaveTextContent('Pick and save files')
    expect(details).toHaveTextContent('It can change your model.')
    // The generic glyph, and no request for an icon the list does not name.
    expect(row.querySelector('svg')).not.toBeNull()
    expect(row.querySelector('img')).toBeNull()
    expect(inst.indexIcon).not.toHaveBeenCalled()
  })

  it('shows the list icon and revokes it on close', async () => {
    const { inst } = fake({ view: indexView({ plugins: [listedPlugin(ALPHA, 'Alpha', { iconSha256: 'a'.repeat(64) })] }) })
    inst.indexIcon.mockResolvedValue('blob:http://localhost/alpha')
    const revoke = vi.spyOn(URL, 'revokeObjectURL').mockImplementation(() => undefined)
    const { unmount } = render(<PluginsPane installer={inst} />)
    const row = await listedRow(ALPHA)
    await waitFor(() => expect(row.querySelector('img')?.getAttribute('src')).toBe('blob:http://localhost/alpha'))
    expect(inst.indexIcon).toHaveBeenCalledWith(ALPHA, true)
    unmount()
    expect(revoke).toHaveBeenCalledWith('blob:http://localhost/alpha')
  })

  it('has no row for an installed plugin', async () => {
    const { inst } = fake({
      rows: [installedRow(ALPHA, 'Alpha')],
      view: indexView({
        plugins: [listedPlugin(ALPHA, 'Alpha', { offer: offer('current') }), listedPlugin('com.example.beta', 'Beta')],
        installed: [{ id: ALPHA, offer: offer('current'), previousBlocked: false }],
      }),
    })
    render(<PluginsPane installer={inst} />)
    await listedRow('com.example.beta')
    expect((await section()).querySelector(`[data-plugin-listed="${ALPHA}"]`)).toBeNull()
  })

  it('Install: an enabled button that stages what the row shows', async () => {
    const { inst } = fake({ view: indexView({ plugins: [alpha()] }) })
    render(<PluginsPane installer={inst} />)
    const button = within(await listedRow(ALPHA)).getByRole('button', { name: 'Install' })
    expect(button).toBeEnabled()
    fireEvent.click(button)
    await waitFor(() => expect(inst.stageIndex).toHaveBeenCalledWith(ALPHA, '1.2.0'))
    expect(await screen.findByRole('dialog')).toBeInTheDocument()
  })

  const disabled: [string, IndexOffer, string | RegExp][] = [
    ['NeedsHew with a range', offer('needsHew', { needsHew: '>=9.0.0' }), /Needs Hew >=9\.0\.0\. This is Hew \S+\./],
    ['NeedsHew without a range', offer('needsHew'), /Needs a newer Hew\./],
    [
      'NeedsPlugin',
      offer('needsPlugin', {
        version: '1.2.0',
        needsPlugins: [
          { id: 'com.example.base', name: 'Base', range: '^1' },
          { id: 'com.example.core', name: 'Core', range: '^2' },
        ],
      }),
      /Needs Base, Core\. Install that first\./,
    ],
    ['Unreadable', offer('unreadable'), /Hew cannot read the installed copy\. Remove it first\./],
  ]

  it.each(disabled)('%s: Install is disabled and a line says why', async (name, theOffer, line) => {
    const { inst } = fake({
      rows: name === 'Unreadable' ? [{ kind: 'unreadable', id: ALPHA, reason: 'record format 2' }] : [],
      view: indexView({ plugins: [listedPlugin(ALPHA, 'Alpha', { offer: theOffer })] }),
    })
    render(<PluginsPane installer={inst} />)
    const row = await listedRow(ALPHA)
    expect(within(row).getByRole('button', { name: 'Install' })).toBeDisabled()
    expect(row).toHaveTextContent(line)
  })

  it('Blocked: no button, the reason and the link', async () => {
    const link = 'https://example.com/why'
    const { inst } = fake({
      view: indexView({ plugins: [listedPlugin(ALPHA, 'Alpha', { offer: offer('blocked', { reason: 'It deletes models.', link }) })] }),
    })
    render(<PluginsPane installer={inst} />)
    const row = await listedRow(ALPHA)
    expect(row).toHaveTextContent('The Hew plugin list blocked this plugin: It deletes models.')
    expect(within(row).getByRole('link')).toHaveAttribute('href', link)
    expect(within(row).queryByRole('button')).toBeNull()
  })
})

describe('Get plugins: the header and the switch (I49)', () => {
  it('says when the list was last checked and has Refresh, which fetches', async () => {
    const fetchedAt = Date.now() - 2 * MINUTE
    const { inst } = fake({ view: indexView({ fetchedAt, plugins: [alpha()] }) })
    render(<PluginsPane installer={inst} />)
    await listedRow(ALPHA)
    const region = await section()
    expect(region.querySelector('time')).toHaveAttribute('datetime', new Date(fetchedAt).toISOString())
    expect(within(region).queryByRole('button', { name: 'Check now' })).toBeNull()
    expect(inst.indexRefresh).not.toHaveBeenCalled()
    fireEvent.click(within(region).getByRole('button', { name: 'Refresh' }))
    await waitFor(() => expect(inst.indexRefresh).toHaveBeenCalledTimes(1))
  })

  it('the switch is the check-sources setting, both ways', async () => {
    const { inst } = fake()
    render(<PluginsPane installer={inst} />)
    const box = within(await section()).getByRole('switch', { name: SWITCH })
    expect(box).toBeChecked()
    fireEvent.click(box)
    expect(getCheckSources()).toBe(false)
    expect(box).not.toBeChecked()
    act(() => setCheckSources(true))
    expect(box).toBeChecked()
  })
})

describe('Get plugins: fetching on opening (I42)', () => {
  it('fetches once when the cached list is older than ten minutes', async () => {
    const { inst } = fake({ view: indexView({ fetchedAt: OLD(), plugins: [alpha()] }) })
    render(<PluginsPane installer={inst} />)
    await waitFor(() => expect(inst.indexRefresh).toHaveBeenCalledTimes(1))
    await listedRow(ALPHA)
    expect(inst.indexRefresh).toHaveBeenCalledTimes(1)
  })

  it('does not fetch a list nine minutes old', async () => {
    const { inst } = fake({ view: indexView({ fetchedAt: Date.now() - 9 * MINUTE, plugins: [alpha()] }) })
    render(<PluginsPane installer={inst} />)
    await listedRow(ALPHA)
    expect(inst.indexRefresh).not.toHaveBeenCalled()
  })

  it('with the setting off fetches nothing until the person presses Refresh', async () => {
    setCheckSources(false)
    const { inst } = fake({ view: indexView({ fetchedAt: OLD(), plugins: [alpha()] }) })
    render(<PluginsPane installer={inst} />)
    await listedRow(ALPHA)
    expect(inst.indexRefresh).not.toHaveBeenCalled()
    fireEvent.click(within(await section()).getByRole('button', { name: 'Refresh' }))
    await waitFor(() => expect(inst.indexRefresh).toHaveBeenCalledTimes(1))
  })
})

describe('Get plugins: section states (I49)', () => {
  const none = () => indexView({ state: 'none', fetchedAt: undefined })

  it('first fetch, no cache: Loading, no rows', async () => {
    const { inst } = fake({ view: none() })
    inst.indexRefresh.mockImplementation(() => new Promise<IndexView>(() => undefined))
    render(<PluginsPane installer={inst} />)
    const region = await section()
    await waitFor(() => expect(inst.indexRefresh).toHaveBeenCalledTimes(1))
    expect(region).toHaveTextContent(/Loading(\.\.\.|…)/)
    expect(region.querySelector('[data-plugin-listed]')).toBeNull()
    expect(within(region).getByRole('button', { name: 'Check now' })).toBeDisabled()
  })

  it('fetch running with a cache: the cached rows, the button disabled', async () => {
    const { inst } = fake({ view: indexView({ fetchedAt: OLD(), plugins: [alpha()] }) })
    inst.indexRefresh.mockImplementation(() => new Promise<IndexView>(() => undefined))
    render(<PluginsPane installer={inst} />)
    const row = await listedRow(ALPHA)
    await waitFor(() => expect(inst.indexRefresh).toHaveBeenCalledTimes(1))
    const region = await section()
    await waitFor(() => expect(within(region).getByRole('button', { name: 'Refresh' })).toBeDisabled())
    expect(within(row).getByRole('button', { name: 'Install' })).toBeDisabled()
    expect(region).not.toHaveTextContent(/Loading(\.\.\.|…)/)
  })

  it('ready and empty: says no plugins are listed', async () => {
    const { inst } = fake()
    render(<PluginsPane installer={inst} />)
    expect(await within(await section()).findByText('No plugins are listed yet.')).toBeInTheDocument()
  })

  it('stale: the line with the time, the rows, controls enabled', async () => {
    const fetchedAt = OLD()
    const f = fake({ view: indexView({ fetchedAt, plugins: [alpha()] }) })
    f.inst.indexRefresh.mockImplementation(async () => {
      f.setView(indexView({ fetchedAt, stale: true, plugins: [alpha()] }))
      throw new PluginError('network', 'Hew could not reach the server.')
    })
    render(<PluginsPane installer={f.inst} />)
    const region = await section()
    await waitFor(() => expect(region).toHaveTextContent(/Could not reach the plugin list\. Showing the list from .*\d.*\./))
    const row = await listedRow(ALPHA)
    expect(within(row).getByRole('button', { name: 'Install' })).toBeEnabled()
    expect(within(region).getByRole('button', { name: 'Refresh' })).toBeEnabled()
  })

  it('fetch failed, no cache: the reason and Retry, and file install still works', async () => {
    const f = fake({ view: none() })
    f.inst.indexRefresh.mockRejectedValueOnce(new PluginError('network', 'Hew could not reach the server.'))
    render(<PluginsPane installer={f.inst} />)
    const region = await section()
    expect(await within(region).findByText('Hew could not reach the server.')).toBeInTheDocument()
    expect(screen.getByRole('button', { name: 'Install…' })).toBeEnabled()
    f.inst.indexRefresh.mockImplementation(async () => {
      const next = indexView({ plugins: [alpha()] })
      f.setView(next)
      return next
    })
    fireEvent.click(within(region).getByRole('button', { name: 'Retry' }))
    await listedRow(ALPHA)
    expect(within(region).queryByText('Hew could not reach the server.')).toBeNull()
  })

  it('a list that does not read is said, and the cached rows remain', async () => {
    const { inst } = fake({ view: indexView({ plugins: [alpha()] }) })
    inst.indexRefresh.mockRejectedValue(new PluginError('plugin_list_invalid', 'Hew could not read the plugin list.'))
    render(<PluginsPane installer={inst} />)
    await listedRow(ALPHA)
    fireEvent.click(within(await section()).getByRole('button', { name: 'Refresh' }))
    expect(await screen.findByText('Hew could not read the plugin list.')).toBeInTheDocument()
    expect(await listedRow(ALPHA)).toBeInTheDocument()
  })

  it('setting off, no cache: Check now, and nothing is fetched before it', async () => {
    setCheckSources(false)
    const { inst } = fake({ view: none() })
    render(<PluginsPane installer={inst} />)
    const region = await section()
    const button = await within(region).findByRole('button', { name: 'Check now' })
    expect(button).toBeEnabled()
    expect(region).not.toHaveTextContent(/Loading(\.\.\.|…)/)
    expect(region.querySelector('[data-plugin-listed]')).toBeNull()
    expect(inst.indexRefresh).not.toHaveBeenCalled()
    fireEvent.click(button)
    await waitFor(() => expect(inst.indexRefresh).toHaveBeenCalledTimes(1))
  })

  it('setting off with a cache: the cached rows, controls enabled', async () => {
    setCheckSources(false)
    const { inst } = fake({ view: indexView({ fetchedAt: OLD(), plugins: [alpha()] }) })
    render(<PluginsPane installer={inst} />)
    const row = await listedRow(ALPHA)
    expect(within(row).getByRole('button', { name: 'Install' })).toBeEnabled()
    expect(within(await section()).getByRole('button', { name: 'Refresh' })).toBeEnabled()
    expect(inst.indexRefresh).not.toHaveBeenCalled()
  })

  it('setting off: icons are asked for without fetching, until a press', async () => {
    setCheckSources(false)
    const { inst } = fake({ view: indexView({ fetchedAt: OLD(), plugins: [listedPlugin(ALPHA, 'Alpha', { iconSha256: 'a'.repeat(64) })] }) })
    render(<PluginsPane installer={inst} />)
    await listedRow(ALPHA)
    await waitFor(() => expect(inst.indexIcon).toHaveBeenCalledWith(ALPHA, false))
    expect(inst.indexIcon).not.toHaveBeenCalledWith(ALPHA, true)
    fireEvent.click(within(await section()).getByRole('button', { name: 'Refresh' }))
    await waitFor(() => expect(inst.indexIcon).toHaveBeenCalledWith(ALPHA, true))
  })

  it('off: one line, no rows, no button, no switch, and cards show no offers', async () => {
    const { inst } = fake({
      rows: [installedRow(ALPHA, 'Alpha')],
      view: indexView({ state: 'off', fetchedAt: undefined }),
    })
    render(<PluginsPane installer={inst} />)
    const region = await section()
    expect(await within(region).findByText(OFF_LINE)).toBeInTheDocument()
    expect(region.querySelector('[data-plugin-listed]')).toBeNull()
    expect(within(region).queryByRole('button')).toBeNull()
    expect(within(region).queryByRole('switch')).toBeNull()
    expect(screen.queryByRole('button', { name: /^Update to/ })).toBeNull()
    expect(inst.indexRefresh).not.toHaveBeenCalled()
  })
})

describe('installed cards by offer (I50)', () => {
  function withCard(theOffer: IndexOffer, over: Partial<Installed> = {}, extra: Parameters<typeof installedRow>[3] = {}, previousBlocked = false) {
    return fake({
      rows: [installedRow(ALPHA, 'Alpha', over, extra)],
      view: indexView({
        plugins: [listedPlugin(ALPHA, 'Alpha', { offer: theOffer })],
        installed: [{ id: ALPHA, offer: theOffer, previousBlocked }],
        updates: theOffer.kind === 'update' || theOffer.kind === 'replace' ? 1 : 0,
      }),
    })
  }

  const blocked = { blocked: { reason: 'It deletes models.', version: '1.0.0' } }
  const BLOCKED_LINE = /The Hew plugin list blocked this plugin: It deletes models\./

  it('Update: an "Update to <version>" button that stages it', async () => {
    const { inst } = withCard(offer('update', { version: '1.2.0' }))
    render(<PluginsPane installer={inst} />)
    const li = await card(ALPHA)
    fireEvent.click(await within(li).findByRole('button', { name: 'Update to 1.2.0' }))
    await waitFor(() => expect(inst.stageIndex).toHaveBeenCalledWith(ALPHA, '1.2.0'))
    expect(await screen.findByRole('dialog')).toBeInTheDocument()
  })

  it('Replace: the blocked line and an "Install <version>" button', async () => {
    const { inst } = withCard(offer('replace', { version: '1.1.0', reason: 'It deletes models.' }), blocked)
    render(<PluginsPane installer={inst} />)
    const li = await card(ALPHA)
    const button = await within(li).findByRole('button', { name: 'Install 1.1.0' })
    expect(within(li).getAllByText(BLOCKED_LINE).length).toBeGreaterThan(0)
    fireEvent.click(button)
    await waitFor(() => expect(inst.stageIndex).toHaveBeenCalledWith(ALPHA, '1.1.0'))
  })

  it('Blocked: the blocked line, no install button, and the switch only turns off', async () => {
    const { inst } = withCard(offer('blocked', { reason: 'It deletes models.' }), blocked)
    render(<PluginsPane installer={inst} />)
    const li = await card(ALPHA)
    expect((await within(li).findAllByText(BLOCKED_LINE)).length).toBeGreaterThan(0)
    expect(within(li).queryByRole('button', { name: /^(Update to|Install )/ })).toBeNull()
    const box = within(li).getByRole('switch', { name: 'Turn Alpha on or off' })
    expect(box).toBeEnabled()
    fireEvent.click(box)
    await waitFor(() => expect(inst.setEnabled).toHaveBeenCalledWith(ALPHA, false))
  })

  it('Blocked and off: the switch cannot turn it on', async () => {
    const { inst } = withCard(offer('blocked', { reason: 'It deletes models.' }), { ...blocked, enabled: false })
    render(<PluginsPane installer={inst} />)
    const li = await card(ALPHA)
    expect((await within(li).findAllByText(BLOCKED_LINE)).length).toBeGreaterThan(0)
    const box = within(li).getByRole('switch', { name: 'Turn Alpha on or off' })
    expect(box).toBeDisabled()
    expect(inst.setEnabled).not.toHaveBeenCalled()
  })

  it('NeedsPlugin: says which version needs which plugins', async () => {
    const { inst } = withCard(
      offer('needsPlugin', { version: '1.2.0', needsPlugins: [{ id: 'com.example.base', name: 'Base', range: '^1' }] }),
    )
    render(<PluginsPane installer={inst} />)
    const li = await card(ALPHA)
    await waitFor(() => expect(li).toHaveTextContent('Version 1.2.0 needs Base.'))
    expect(within(li).queryByRole('button', { name: /^Update to/ })).toBeNull()
  })

  it('Current with a newer version: says it needs a newer Hew', async () => {
    const { inst } = withCard(offer('current', { newer: '2.0.0' }))
    render(<PluginsPane installer={inst} />)
    const li = await card(ALPHA)
    await waitFor(() => expect(li).toHaveTextContent('Version 2.0.0 needs a newer Hew.'))
  })

  it('Unlisted: an install from the list says so, an install from a file does not', async () => {
    const view = indexView({
      installed: [
        { id: ALPHA, offer: offer('unlisted'), previousBlocked: false },
        { id: 'com.example.beta', offer: offer('unlisted'), previousBlocked: false },
      ],
    })
    const { inst } = fake({
      rows: [installedRow(ALPHA, 'Alpha'), installedRow('com.example.beta', 'Beta', { source: { kind: 'file', name: 'b.hewplugin' } })],
      view,
    })
    render(<PluginsPane installer={inst} />)
    const li = await card(ALPHA)
    await waitFor(() => expect(li).toHaveTextContent('No longer on the Hew plugin list.'))
    expect(await card('com.example.beta')).not.toHaveTextContent('No longer on the Hew plugin list.')
  })

  it('previousBlocked: Roll back is disabled and names the version', async () => {
    const { inst } = withCard(offer('current'), { version: '1.2.0' }, { previous_version: '1.1.0' }, true)
    render(<PluginsPane installer={inst} />)
    const li = await card(ALPHA)
    await waitFor(() => expect(li).toHaveTextContent('The Hew plugin list blocked version 1.1.0.'))
    expect(within(li).getByRole('button', { name: 'Roll back to 1.1.0' })).toBeDisabled()
  })

  it('a blocked plugin’s optional permissions are locked, and say why', async () => {
    const { inst } = withCard(offer('blocked', { reason: 'It deletes models.' }), blocked, { optionalPermissions: ['files'] })
    render(<PluginsPane installer={inst} />)
    fireEvent.click(within(await card(ALPHA)).getByRole('button', { name: 'Details of Alpha' }))
    const box = await screen.findByRole('switch', { name: `Allow: ${permissionText('files')}` })
    expect(box).toBeDisabled()
    expect(document.querySelector('[data-optional-locked]')).toHaveTextContent(/plugin list/i)
  })

  it('Remove is unchanged on an offering card, its refusal included (I56)', async () => {
    const { inst } = withCard(offer('update', { version: '1.2.0' }))
    inst.uninstall.mockRejectedValue(new PluginError('dependency_missing', 'Other plugins still need it: com.example.top.'))
    render(<PluginsPane installer={inst} />)
    const li = await card(ALPHA)
    await within(li).findByRole('button', { name: 'Update to 1.2.0' })
    fireEvent.click(within(li).getByRole('button', { name: 'Uninstall' }))
    fireEvent.click(within(screen.getByRole('group', { name: 'Uninstall Alpha?' })).getByRole('button', { name: 'Uninstall' }))
    await waitFor(() => expect(inst.uninstall).toHaveBeenCalledWith(ALPHA))
    expect(await screen.findByRole('alert')).toHaveTextContent('Other plugins still need it: com.example.top.')
  })
})

describe('installing from the list (I51)', () => {
  const view = () => indexView({ plugins: [alpha()] })

  async function press() {
    fireEvent.click(within(await listedRow(ALPHA)).getByRole('button', { name: 'Install' }))
    return screen.findByRole('dialog')
  }

  it('shows the consent sheet and commits only on Install, turning nothing on by itself', async () => {
    const f = fake({ view: view() })
    render(<PluginsPane installer={f.inst} />)
    const dialog = await press()
    expect(f.inst.commit).not.toHaveBeenCalled()
    const asked = f.inst.indexView.mock.calls.length
    fireEvent.click(within(dialog).getByRole('button', { name: 'Install' }))
    await waitFor(() => expect(f.inst.commit).toHaveBeenCalledWith('tok', true))
    await waitFor(() => expect(screen.queryByRole('dialog')).toBeNull())
    expect(f.inst.setEnabled).not.toHaveBeenCalled()
    // What the pane wrote changes: the store says so, and the view is read again.
    f.change({ rows: [installedRow(ALPHA, 'Alpha')] })
    await waitFor(() => expect(f.inst.indexView.mock.calls.length).toBeGreaterThan(asked))
    await waitFor(async () => expect((await section()).querySelector(`[data-plugin-listed="${ALPHA}"]`)).toBeNull())
  })

  it('Cancel drops the pending install', async () => {
    const { inst } = fake({ view: view() })
    render(<PluginsPane installer={inst} />)
    fireEvent.click(within(await press()).getByRole('button', { name: 'Cancel' }))
    await waitFor(() => expect(inst.commit).toHaveBeenCalledWith('tok', false))
    expect(screen.queryByRole('dialog')).toBeNull()
  })

  it('on the desktop a no in the native confirmation installs nothing', async () => {
    const { inst } = fake({ view: view(), tier: 'desktop' })
    inst.commit.mockResolvedValue(null)
    render(<PluginsPane installer={inst} />)
    fireEvent.click(within(await press()).getByRole('button', { name: 'Install' }))
    expect(await screen.findByText('Nothing was installed.')).toBeInTheDocument()
  })

  it('shows a refused download as its text and no sheet', async () => {
    const { inst } = fake({ view: view() })
    inst.stageIndex.mockRejectedValue(new PluginError('install_hash_mismatch', 'The download did not match the plugin list. Try again later.'))
    render(<PluginsPane installer={inst} />)
    fireEvent.click(within(await listedRow(ALPHA)).getByRole('button', { name: 'Install' }))
    expect(await screen.findByText('The download did not match the plugin list. Try again later.')).toBeInTheDocument()
    expect(screen.queryByRole('dialog')).toBeNull()
  })

  it('refreshes the view when the version is no longer there', async () => {
    const f = fake({ view: view() })
    f.inst.stageIndex.mockImplementation(async () => {
      f.setView(indexView())
      throw new PluginError('install_not_on_list', 'This version is no longer available.')
    })
    render(<PluginsPane installer={f.inst} />)
    fireEvent.click(within(await listedRow(ALPHA)).getByRole('button', { name: 'Install' }))
    expect(await screen.findByText('This version is no longer available.')).toBeInTheDocument()
    await waitFor(async () => expect((await section()).querySelector(`[data-plugin-listed="${ALPHA}"]`)).toBeNull())
  })
})

describe('busy (I49)', () => {
  const view = () =>
    indexView({
      plugins: [alpha(), listedPlugin('com.example.beta', 'Beta')],
      installed: [
        { id: 'com.example.old', offer: offer('update', { version: '2.0.0' }), previousBlocked: false },
        { id: 'com.example.bad', offer: offer('replace', { version: '3.0.0', reason: 'No.' }), previousBlocked: false },
      ],
      updates: 2,
    })
  const rows = () => [installedRow('com.example.old', 'Old'), installedRow('com.example.bad', 'Bad', { blocked: { reason: 'No.' } })]

  async function expectAllDisabled() {
    const region = await section()
    const other = within(await listedRow('com.example.beta')).getByRole('button', { name: 'Install' })
    await waitFor(() => expect(other).toBeDisabled())
    expect(within(region).getByRole('button', { name: 'Refresh' })).toBeDisabled()
    expect(within(await card('com.example.old')).getByRole('button', { name: 'Update to 2.0.0' })).toBeDisabled()
    expect(within(await card('com.example.bad')).getByRole('button', { name: 'Install 3.0.0' })).toBeDisabled()
  }

  it('disables every Install, Update, Replace and Refresh while a stage runs', async () => {
    const { inst } = fake({ rows: rows(), view: view() })
    inst.stageIndex.mockImplementation(() => new Promise<PendingView>(() => undefined))
    render(<PluginsPane installer={inst} />)
    fireEvent.click(within(await listedRow(ALPHA)).getByRole('button', { name: 'Install' }))
    await expectAllDisabled()
  })

  it('and while the commit runs', async () => {
    const { inst } = fake({ rows: rows(), view: view() })
    inst.commit.mockImplementation(() => new Promise<Installed | null>(() => undefined))
    render(<PluginsPane installer={inst} />)
    fireEvent.click(within(await listedRow(ALPHA)).getByRole('button', { name: 'Install' }))
    fireEvent.click(within(await screen.findByRole('dialog')).getByRole('button', { name: 'Install' }))
    await waitFor(() => expect(inst.commit).toHaveBeenCalled())
    await expectAllDisabled()
  })
})

describe('the update count the pane writes (I53)', () => {
  const updating = () => indexView({ installed: [{ id: ALPHA, offer: offer('update', { version: '1.2.0' }), previousBlocked: false }], updates: 1 })

  it('writes the count, and again after the store changes', async () => {
    const f = fake({ rows: [installedRow(ALPHA, 'Alpha')], view: updating() })
    render(<PluginsPane installer={f.inst} />)
    await waitFor(() => expect(localStorage.getItem('hew.plugin.updates')).toBe('1'))
    f.change({ view: indexView() })
    await waitFor(() => expect(localStorage.getItem('hew.plugin.updates')).toBe('0'))
  })

  it('writes zero while the list is off', async () => {
    localStorage.setItem('hew.plugin.updates', '2')
    const { inst } = fake({ view: indexView({ state: 'off' }) })
    render(<PluginsPane installer={inst} />)
    await waitFor(() => expect(localStorage.getItem('hew.plugin.updates')).toBe('0'))
  })
})

describe('consent and source lines for the list (I52)', () => {
  const sheet = (over: Partial<ConsentPayload> = {}) => {
    render(<ConsentSheet consent={consent(over)} onInstall={() => {}} onCancel={() => {}} />)
    return screen.getByRole('dialog')
  }

  it('names the list and the source in place of the unsigned line', () => {
    const dialog = sheet()
    expect(dialog).toHaveTextContent(LISTED)
    expect(dialog).not.toHaveTextContent('Unsigned.')
    expect(dialog).not.toHaveTextContent('From index')
  })

  it('adds the start-check sentence while the setting is on', () => {
    expect(sheet()).toHaveTextContent(START_CHECK)
  })

  it('leaves it out while the setting is off', () => {
    setCheckSources(false)
    const dialog = sheet()
    expect(dialog).toHaveTextContent(LISTED)
    expect(dialog).not.toHaveTextContent(START_CHECK)
  })

  it('a file install keeps the unsigned line and gets neither', () => {
    const dialog = sheet({ source: { kind: 'file', name: 'a.hewplugin' }, listed: null, unsigned: true })
    expect(dialog).toHaveTextContent('Unsigned. Hew cannot tell who made this.')
    expect(dialog).not.toHaveTextContent('From the Hew plugin list')
    expect(dialog).not.toHaveTextContent(START_CHECK)
  })

  it('the card and the detail page say the same', async () => {
    const { inst } = fake({ rows: [installedRow(ALPHA, 'Alpha')] })
    render(<PluginsPane installer={inst} />)
    const li = await card(ALPHA)
    expect(li).toHaveTextContent(LISTED)
    fireEvent.click(within(li).getByRole('button', { name: 'Details of Alpha' }))
    await screen.findByRole('tab', { name: 'Overview' })
    expect(document.body).toHaveTextContent(LISTED)
    expect(document.body).not.toHaveTextContent('From index')
  })
})

// What a press does after `install_not_on_list` (I31): one fetch of the list,
// then one retry or a disabled button. Both screens share `stageListed`.
const GONE = 'This version is no longer available.'
const pluginLines = () => LogStore.getEntries().filter((e) => e.source === 'plugins').map((e) => e.message)
const notOnList = () => new PluginError('install_not_on_list', GONE)

const listAt = (version: string, theOffer: IndexOffer = offer('install', { version })) =>
  indexView({ plugins: [listedPlugin(ALPHA, 'Alpha', { version, offer: theOffer })] })
const cardAt = (kind: 'update' | 'replace', version: string) =>
  indexView({
    plugins: [listedPlugin(ALPHA, 'Alpha', { version, offer: offer(kind, { version }) })],
    installed: [{ id: ALPHA, offer: offer(kind, { version }), previousBlocked: false }],
    updates: 1,
  })
const NEEDS_BASE = offer('needsPlugin', { version: '1.2.0', needsPlugins: [{ id: 'com.example.base', name: 'Base', range: '^1' }] })
const CARD_LABEL = { update: (v: string) => `Update to ${v}`, replace: (v: string) => `Install ${v}` }

describe.each(['web', 'desktop'] as const)('a version the list no longer has (I31), %s', (tier) => {
  function mount(initial: { rows?: Listed[]; view?: IndexView }) {
    const f = fake({ ...initial, tier })
    render(<PluginsPane installer={f.inst} />)
    return f
  }

  const installButton = async () => within(await listedRow(ALPHA)).getByRole('button', { name: 'Install' })
  const refreshButton = async () => within(await section()).getByRole('button', { name: 'Refresh' })

  /** The press is over: the fetch was made and nothing is running. */
  async function settled(f: ReturnType<typeof fake>, fetches = 1) {
    await waitFor(() => expect(f.inst.indexRefresh).toHaveBeenCalledTimes(fetches))
    await waitFor(async () => expect(await refreshButton()).toBeEnabled())
  }

  async function expectRowGone() {
    await waitFor(async () => {
      expect(await listedRow(ALPHA)).toHaveTextContent(GONE)
      expect(await installButton()).toBeDisabled()
    })
  }

  /** A listed row whose package is not there, with the list unchanged. */
  async function pressUnchanged() {
    const f = mount({ view: listAt('1.2.0') })
    f.inst.stageIndex.mockRejectedValue(notOnList())
    fireEvent.click(await installButton())
    await settled(f)
    await expectRowGone()
    return f
  }

  it('a changed offer is staged once more, at the new version', async () => {
    const f = mount({ view: listAt('1.2.0') })
    f.inst.stageIndex.mockRejectedValueOnce(notOnList())
    f.inst.indexRefresh.mockImplementation(async () => f.setView(listAt('1.3.0')))
    fireEvent.click(await installButton())
    await waitFor(() => expect(f.inst.stageIndex).toHaveBeenCalledTimes(2))
    expect(f.inst.stageIndex).toHaveBeenLastCalledWith(ALPHA, '1.3.0')
    expect(await screen.findByRole('dialog')).toBeInTheDocument()
    expect(f.inst.indexRefresh).toHaveBeenCalledTimes(1)
    expect(screen.queryByText(GONE)).toBeNull()
  })

  it('a retry that succeeds writes no log line', async () => {
    const f = mount({ view: listAt('1.2.0') })
    f.inst.stageIndex.mockRejectedValueOnce(notOnList())
    f.inst.indexRefresh.mockImplementation(async () => f.setView(listAt('1.3.0')))
    fireEvent.click(await installButton())
    expect(await screen.findByRole('dialog')).toBeInTheDocument()
    expect(pluginLines()).toEqual([])
  })

  it('a press refused twice writes one log line, with the plugin id', async () => {
    const f = mount({ view: listAt('1.2.0') })
    f.inst.stageIndex.mockRejectedValue(notOnList())
    f.inst.indexRefresh.mockImplementation(async () => f.setView(listAt('1.3.0')))
    fireEvent.click(await installButton())
    await waitFor(() => expect(f.inst.stageIndex).toHaveBeenCalledTimes(2))
    await settled(f)
    await expectRowGone()
    expect(pluginLines()).toEqual([`[install_not_on_list] ${ALPHA}`])
  })

  it('a refusal the row answers with its own line writes no log line', async () => {
    const f = mount({ view: listAt('1.2.0') })
    f.inst.stageIndex.mockRejectedValue(notOnList())
    f.inst.indexRefresh.mockImplementation(async () => f.setView(listAt('1.2.0', NEEDS_BASE)))
    fireEvent.click(await installButton())
    await settled(f)
    expect(await listedRow(ALPHA)).toHaveTextContent('Needs Base. Install that first.')
    expect(pluginLines()).toEqual([])
  })

  it('a refusal with nothing left to offer shows its line and writes one log line', async () => {
    const f = mount({ view: listAt('1.2.0') })
    f.inst.stageIndex.mockRejectedValue(notOnList())
    f.inst.indexRefresh.mockImplementation(async () => f.setView(indexView()))
    fireEvent.click(await installButton())
    expect(await screen.findByText(GONE)).toBeInTheDocument()
    expect(pluginLines()).toEqual([`[install_not_on_list] ${ALPHA}`])
  })

  it('retries only once: a second refusal disables the row', async () => {
    const f = mount({ view: listAt('1.2.0') })
    f.inst.stageIndex.mockRejectedValue(notOnList())
    f.inst.indexRefresh.mockImplementation(async () => f.setView(listAt('1.3.0')))
    fireEvent.click(await installButton())
    await waitFor(() => expect(f.inst.stageIndex).toHaveBeenCalledTimes(2))
    await settled(f)
    await expectRowGone()
    expect(f.inst.stageIndex).toHaveBeenCalledTimes(2)
    expect(screen.queryByRole('dialog')).toBeNull()
  })

  it.each(['update', 'replace'] as const)('a changed offer on an installed card (%s) is staged once more', async (kind) => {
    const f = mount({ rows: [installedRow(ALPHA, 'Alpha')], view: cardAt(kind, '1.2.0') })
    f.inst.stageIndex.mockRejectedValueOnce(notOnList())
    f.inst.indexRefresh.mockImplementation(async () => f.setView(cardAt(kind, '1.3.0')))
    fireEvent.click(await within(await card(ALPHA)).findByRole('button', { name: CARD_LABEL[kind]('1.2.0') }))
    await waitFor(() => expect(f.inst.stageIndex).toHaveBeenCalledTimes(2))
    expect(f.inst.stageIndex).toHaveBeenLastCalledWith(ALPHA, '1.3.0')
    expect(await screen.findByRole('dialog')).toBeInTheDocument()
  })

  it('an unchanged offer disables the row with its line, and a re-read keeps it so', async () => {
    const f = await pressUnchanged()
    expect(f.inst.stageIndex).toHaveBeenCalledTimes(1)
    expect(screen.queryByRole('dialog')).toBeNull()
    const reads = f.inst.indexView.mock.calls.length
    f.change({})
    await waitFor(() => expect(f.inst.indexView.mock.calls.length).toBeGreaterThan(reads))
    await expectRowGone()
  })

  it('compares with the cached offer read after the refusal, not with the row as drawn', async () => {
    const f = mount({ view: listAt('1.2.0') })
    f.inst.stageIndex.mockRejectedValue(notOnList())
    await installButton()
    // The cache moved on without the row being drawn again; its package is the one missing.
    f.setView(listAt('1.3.0'))
    fireEvent.click(await installButton())
    await settled(f)
    await expectRowGone()
    expect(f.inst.stageIndex).toHaveBeenCalledTimes(1)
  })

  it.each(['update', 'replace'] as const)('an unchanged offer disables the installed card’s button (%s)', async (kind) => {
    const f = mount({ rows: [installedRow(ALPHA, 'Alpha')], view: cardAt(kind, '1.2.0') })
    f.inst.stageIndex.mockRejectedValue(notOnList())
    const name = CARD_LABEL[kind]('1.2.0')
    fireEvent.click(await within(await card(ALPHA)).findByRole('button', { name }))
    await settled(f)
    await waitFor(async () => {
      expect(await card(ALPHA)).toHaveTextContent(GONE)
      expect(within(await card(ALPHA)).getByRole('button', { name })).toBeDisabled()
    })
    expect(f.inst.stageIndex).toHaveBeenCalledTimes(1)
  })

  it('a failed fetch disables the row', async () => {
    const f = mount({ view: listAt('1.2.0') })
    f.inst.stageIndex.mockRejectedValue(notOnList())
    f.inst.indexRefresh.mockRejectedValue(new PluginError('network', 'Hew could not reach the server.'))
    fireEvent.click(await installButton())
    await settled(f)
    await expectRowGone()
    expect(f.inst.stageIndex).toHaveBeenCalledTimes(1)
  })

  it('Refresh enables the row again, though the offer is the same', async () => {
    const f = await pressUnchanged()
    fireEvent.click(await refreshButton())
    await settled(f, 2)
    await waitFor(async () => expect(await installButton()).toBeEnabled())
    expect(await listedRow(ALPHA)).not.toHaveTextContent(GONE)
  })

  it('a later list with a changed offer enables the row again', async () => {
    const f = await pressUnchanged()
    f.change({ view: listAt('1.3.0') })
    await waitFor(async () => expect(await installButton()).toBeEnabled())
    expect(await listedRow(ALPHA)).not.toHaveTextContent(GONE)
  })

  it('fetches after the refusal with the check-sources setting off', async () => {
    setCheckSources(false)
    const f = mount({ view: listAt('1.2.0') })
    f.inst.stageIndex.mockRejectedValue(notOnList())
    await installButton()
    expect(f.inst.indexRefresh).not.toHaveBeenCalled()
    fireEvent.click(await installButton())
    await settled(f)
    await expectRowGone()
    expect(getCheckSources()).toBe(false)
  })

  it.each(['the cached list already says so', 'the fetch brings it'])('a row that now needs a plugin shows its own line, with no retry: %s', async (when) => {
    const f = mount({ view: listAt('1.2.0') })
    f.inst.stageIndex.mockRejectedValue(notOnList())
    await installButton()
    if (when === 'the fetch brings it') f.inst.indexRefresh.mockImplementation(async () => f.setView(listAt('1.2.0', NEEDS_BASE)))
    else f.setView(listAt('1.2.0', NEEDS_BASE))
    fireEvent.click(await installButton())
    await settled(f)
    await waitFor(async () => expect(await listedRow(ALPHA)).toHaveTextContent('Needs Base. Install that first.'))
    expect(await installButton()).toBeDisabled()
    expect(await listedRow(ALPHA)).not.toHaveTextContent(GONE)
    expect(f.inst.stageIndex).toHaveBeenCalledTimes(1)
  })
})
