// @vitest-environment jsdom
/* oxlint-disable lingui/no-unlocalized-strings -- test data and the sheet's English copy. */
// Shop Mode's Plugins sheet: INDEX-PLAN I55, with I42, I49, I50, I51, I53 and I56.

import { createRef } from 'react'
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest'
import { act, cleanup, fireEvent, render, screen, waitFor, within } from '@testing-library/react'
import { requiresPreview } from '../test/requiresPreview'
import { getCheckSources, setCheckSources } from '../settings/checkSources'
import { installedRecord, installedRow, indexView, listedPlugin, MINUTE, offer } from './indexViewKit'
import { PluginError } from './pluginError'
import { ShopPluginManager } from './ShopPluginManager'
import type { ConsentPayload, IndexOffer, IndexPlugin, IndexView, Installed, Listed, PendingView, PluginInstaller } from './types'

beforeEach((ctx) => requiresPreview(ctx, 'plugins'))
beforeEach(() => localStorage.clear())
afterEach(() => {
  cleanup()
  vi.restoreAllMocks()
  vi.unstubAllGlobals()
  localStorage.clear()
})

const SWITCH = 'Check for new and changed items'
const OFF_LINE = 'This copy of Hew does not reach the plugin list. Install from a file.'
const BLOCKED_LINE = /The Hew plugin list blocked this plugin: It deletes models\./
const OLD = () => Date.now() - 11 * MINUTE
const ALPHA = 'com.example.alpha'
const BETA = 'com.example.beta'

/** A listed plugin that Shop shows. */
const inShop = (id: string, name: string, over: Partial<IndexPlugin> = {}) => listedPlugin(id, name, { shop: true, ...over })
const alpha = () => inShop(ALPHA, 'Alpha')

function consent(): ConsentPayload {
  return {
    id: ALPHA,
    name: 'Alpha',
    version: '1.2.0',
    permissions: [{ name: 'model.read', text: '' }],
    optional: [],
    warnings: [],
    on_startup: false,
    activation_reason: null,
    signer: null,
    unsigned: false,
    source: { kind: 'index', id: ALPHA, url: 'github:acme/tools' },
    listed: 'github:acme/tools',
    replaces: null,
    update: null,
  } as ConsentPayload
}

function fake(initial: { rows?: Listed[]; view?: IndexView } = {}) {
  let rows = initial.rows ?? []
  let current = initial.view ?? indexView()
  const listeners = new Set<() => void>()
  const inst = {
    tier: 'web' as const,
    list: vi.fn(async () => rows),
    pickAndStage: vi.fn(async (): Promise<PendingView | null> => null),
    stageFile: vi.fn(async (_f: File): Promise<PendingView> => ({ token: 'tok', consent: consent() })),
    commit: vi.fn(async (_t: string, accept: boolean): Promise<Installed | null> => (accept ? installedRecord(ALPHA) : null)),
    setEnabled: vi.fn(async (_id: string, _on: boolean, _shown?: string): Promise<string[]> => []),
    uninstall: vi.fn(async (_id: string) => undefined),
    rollback: vi.fn(async (id: string) => installedRecord(id)),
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

function open(inst: PluginInstaller, props: { orientation?: 'portrait' | 'landscape'; onClose?: () => void } = {}) {
  const containerRef = createRef<HTMLDivElement>()
  return render(
    <div ref={containerRef}>
      <ShopPluginManager orientation={props.orientation ?? 'portrait'} containerRef={containerRef} onClose={props.onClose ?? (() => {})} installer={inst} />
    </div>,
  )
}

const sheet = () => screen.findByTestId('shop-plugins-sheet')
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

describe('the frame (I55)', () => {
  it.each(['portrait', 'landscape'] as const)('is a bottom sheet named Plugins, with a drag handle, in %s', async (orientation) => {
    const { inst } = fake()
    open(inst, { orientation })
    const root = await sheet()
    expect(root).toHaveAttribute('role', 'dialog')
    expect(root).toHaveAccessibleName('Plugins')
    expect(screen.getByTestId('shop-plugins-sheet-handle')).toBeInTheDocument()
    expect(root.style.position).toBe(orientation === 'landscape' ? 'absolute' : '')
  })

  it('has a close button', async () => {
    const onClose = vi.fn()
    open(fake().inst, { onClose })
    fireEvent.click(within(await sheet()).getByRole('button', { name: 'Close plugins' }))
    expect(onClose).toHaveBeenCalledTimes(1)
  })
})

describe('listed plugins: only what Shop runs (I55)', () => {
  const ids = ['base', 'wanted', 'editor', 'other'].map((n) => `com.example.${n}`)
  const [BASE, WANTED, EDITOR, OTHER] = ids

  it('lists shop plugins and what one of them requires, and no others', async () => {
    const { inst } = fake({
      view: indexView({
        plugins: [
          listedPlugin(BASE, 'Base'),
          inShop(WANTED, 'Wanted', { requires: [BASE] }),
          listedPlugin(EDITOR, 'Editor only', { requires: [OTHER] }),
          listedPlugin(OTHER, 'Other'),
        ],
      }),
    })
    open(inst)
    await listedRow(WANTED)
    await listedRow(BASE)
    const region = await section()
    expect(region.querySelectorAll('[data-plugin-listed]')).toHaveLength(2)
    expect(region.querySelector(`[data-plugin-listed="${EDITOR}"]`)).toBeNull()
    expect(region.querySelector(`[data-plugin-listed="${OTHER}"]`)).toBeNull()
  })

  it('follows requirements all the way down from a shop plugin, cycles included', async () => {
    const { inst } = fake({
      view: indexView({
        plugins: [
          listedPlugin(BASE, 'Base', { requires: [EDITOR] }),
          listedPlugin(EDITOR, 'Mid', { requires: [BASE] }),
          inShop(WANTED, 'Wanted', { requires: [EDITOR] }),
          listedPlugin(OTHER, 'Other'),
        ],
      }),
    })
    open(inst)
    await listedRow(WANTED)
    await listedRow(EDITOR)
    await listedRow(BASE)
    const region = await section()
    expect(region.querySelectorAll('[data-plugin-listed]')).toHaveLength(3)
    expect(region.querySelector(`[data-plugin-listed="${OTHER}"]`)).toBeNull()
  })

  it('says no plugins are listed when none is for Shop', async () => {
    const { inst } = fake({ view: indexView({ plugins: [listedPlugin(ALPHA, 'Alpha')] }) })
    open(inst)
    expect(await within(await section()).findByText('No plugins are listed yet.')).toBeInTheDocument()
  })

  it('has no row for an installed plugin', async () => {
    const { inst } = fake({
      rows: [installedRow(ALPHA, 'Alpha')],
      view: indexView({
        plugins: [inShop(ALPHA, 'Alpha', { offer: offer('current') }), inShop(BETA, 'Beta')],
        installed: [{ id: ALPHA, offer: offer('current'), previousBlocked: false }],
      }),
    })
    open(inst)
    await listedRow(BETA)
    await card(ALPHA)
    expect((await section()).querySelector(`[data-plugin-listed="${ALPHA}"]`)).toBeNull()
  })
})

describe('listed plugin rows (I49)', () => {
  it('shows name, version, author, description, license and what it can do', async () => {
    const { inst } = fake({
      view: indexView({
        plugins: [
          inShop(ALPHA, 'Alpha', {
            permissions: [{ name: 'model.read', text: 'Read the whole model' }],
            optional: [{ name: 'files', text: 'Pick and save files' }],
            warnings: ['It can change your model.'],
          }),
        ],
      }),
    })
    open(inst)
    const row = await listedRow(ALPHA)
    for (const text of ['Alpha', '1.2.0', 'Alpha Author', 'Alpha does things.', 'MIT']) {
      expect(row).toHaveTextContent(text)
    }
    const details = within(row).getByText('What it can do').closest('details') as HTMLElement
    expect(details).toHaveTextContent('Read the model: every object, component, material, tag, and attribute')
    expect(details).toHaveTextContent('Ask you to pick files, and save files you choose')
    expect(details).toHaveTextContent('It can change your model.')
    expect(row.querySelector('svg')).not.toBeNull()
    expect(row.querySelector('img')).toBeNull()
    expect(inst.indexIcon).not.toHaveBeenCalled()
  })

  it('shows the list icon and revokes it on close', async () => {
    const { inst } = fake({ view: indexView({ plugins: [inShop(ALPHA, 'Alpha', { iconSha256: 'a'.repeat(64) })] }) })
    inst.indexIcon.mockResolvedValue('blob:http://localhost/alpha')
    const revoke = vi.spyOn(URL, 'revokeObjectURL').mockImplementation(() => undefined)
    const { unmount } = open(inst)
    const row = await listedRow(ALPHA)
    await waitFor(() => expect(row.querySelector('img')?.getAttribute('src')).toBe('blob:http://localhost/alpha'))
    unmount()
    expect(revoke).toHaveBeenCalledWith('blob:http://localhost/alpha')
  })

  const disabled: [string, IndexOffer, RegExp][] = [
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
      view: indexView({ plugins: [inShop(ALPHA, 'Alpha', { offer: theOffer })] }),
    })
    open(inst)
    const row = await listedRow(ALPHA)
    expect(within(row).getByRole('button', { name: 'Install' })).toBeDisabled()
    expect(row).toHaveTextContent(line)
  })

  it('Blocked: no button, the reason and the link', async () => {
    const link = 'https://example.com/why'
    const { inst } = fake({
      view: indexView({ plugins: [inShop(ALPHA, 'Alpha', { offer: offer('blocked', { reason: 'It deletes models.', link }) })] }),
    })
    open(inst)
    const row = await listedRow(ALPHA)
    expect(row).toHaveTextContent(BLOCKED_LINE)
    expect(within(row).getByRole('link')).toHaveAttribute('href', link)
    expect(within(row).queryByRole('button')).toBeNull()
  })
})

describe('the header, the switch and fetching (I49, I42)', () => {
  it('says when the list was last checked and has Refresh, which fetches', async () => {
    const fetchedAt = Date.now() - 2 * MINUTE
    const { inst } = fake({ view: indexView({ fetchedAt, plugins: [alpha()] }) })
    open(inst)
    await listedRow(ALPHA)
    const region = await section()
    expect(region.querySelector('time')).toHaveAttribute('datetime', new Date(fetchedAt).toISOString())
    expect(within(region).queryByRole('button', { name: 'Check now' })).toBeNull()
    expect(inst.indexRefresh).not.toHaveBeenCalled()
    fireEvent.click(within(region).getByRole('button', { name: 'Refresh' }))
    await waitFor(() => expect(inst.indexRefresh).toHaveBeenCalledTimes(1))
  })

  it('the switch is the check-sources setting, both ways', async () => {
    open(fake().inst)
    const box = within(await section()).getByRole('switch', { name: SWITCH })
    expect(box).toBeChecked()
    fireEvent.click(box)
    expect(getCheckSources()).toBe(false)
    expect(box).not.toBeChecked()
    act(() => setCheckSources(true))
    expect(box).toBeChecked()
  })

  it('opening it fetches once when the cached list is older than ten minutes', async () => {
    const { inst } = fake({ view: indexView({ fetchedAt: OLD(), plugins: [alpha()] }) })
    open(inst)
    await waitFor(() => expect(inst.indexRefresh).toHaveBeenCalledTimes(1))
    await listedRow(ALPHA)
    expect(inst.indexRefresh).toHaveBeenCalledTimes(1)
  })

  it('does not fetch a list nine minutes old', async () => {
    const { inst } = fake({ view: indexView({ fetchedAt: Date.now() - 9 * MINUTE, plugins: [alpha()] }) })
    open(inst)
    await listedRow(ALPHA)
    expect(inst.indexRefresh).not.toHaveBeenCalled()
  })

  it('with the setting off fetches nothing until the person presses Refresh; controls stay enabled', async () => {
    setCheckSources(false)
    const { inst } = fake({ view: indexView({ fetchedAt: OLD(), plugins: [alpha()] }) })
    open(inst)
    const row = await listedRow(ALPHA)
    expect(within(row).getByRole('button', { name: 'Install' })).toBeEnabled()
    expect(inst.indexRefresh).not.toHaveBeenCalled()
    fireEvent.click(within(await section()).getByRole('button', { name: 'Refresh' }))
    await waitFor(() => expect(inst.indexRefresh).toHaveBeenCalledTimes(1))
  })
})

describe('section states (I49)', () => {
  const none = () => indexView({ state: 'none', fetchedAt: undefined })

  it('first fetch, no cache: Loading, no rows', async () => {
    const { inst } = fake({ view: none() })
    inst.indexRefresh.mockImplementation(() => new Promise<IndexView>(() => undefined))
    open(inst)
    const region = await section()
    await waitFor(() => expect(inst.indexRefresh).toHaveBeenCalledTimes(1))
    expect(region).toHaveTextContent(/Loading(\.\.\.|…)/)
    expect(region.querySelector('[data-plugin-listed]')).toBeNull()
    expect(within(region).getByRole('button', { name: 'Check now' })).toBeDisabled()
  })

  it('fetch running with a cache: the cached rows, the button disabled', async () => {
    const { inst } = fake({ view: indexView({ fetchedAt: OLD(), plugins: [alpha()] }) })
    inst.indexRefresh.mockImplementation(() => new Promise<IndexView>(() => undefined))
    open(inst)
    const row = await listedRow(ALPHA)
    const region = await section()
    await waitFor(() => expect(within(region).getByRole('button', { name: 'Refresh' })).toBeDisabled())
    expect(within(row).getByRole('button', { name: 'Install' })).toBeDisabled()
    expect(region).not.toHaveTextContent(/Loading(\.\.\.|…)/)
  })

  it('stale: the line with the time, the rows, controls enabled', async () => {
    const fetchedAt = OLD()
    const f = fake({ view: indexView({ fetchedAt, plugins: [alpha()] }) })
    f.inst.indexRefresh.mockImplementation(async () => {
      f.setView(indexView({ fetchedAt, stale: true, plugins: [alpha()] }))
      throw new PluginError('network', 'Hew could not reach the server.')
    })
    open(f.inst)
    const region = await section()
    await waitFor(() => expect(region).toHaveTextContent(/Could not reach the plugin list\. Showing the list from .*\d.*\./))
    expect(within(await listedRow(ALPHA)).getByRole('button', { name: 'Install' })).toBeEnabled()
    expect(within(region).getByRole('button', { name: 'Refresh' })).toBeEnabled()
  })

  it('fetch failed, no cache: the reason and Retry, and file install still works', async () => {
    const f = fake({ view: none() })
    f.inst.indexRefresh.mockRejectedValueOnce(new PluginError('network', 'Hew could not reach the server.'))
    open(f.inst)
    const region = await section()
    expect(await within(region).findByText('Hew could not reach the server.')).toBeInTheDocument()
    expect(screen.getByRole('button', { name: 'Install from file' })).toBeEnabled()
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
    open(inst)
    await listedRow(ALPHA)
    fireEvent.click(within(await section()).getByRole('button', { name: 'Refresh' }))
    expect(await screen.findByText('Hew could not read the plugin list.')).toBeInTheDocument()
    expect(await listedRow(ALPHA)).toBeInTheDocument()
  })

  it('setting off, no cache: Check now, and nothing is fetched before it', async () => {
    setCheckSources(false)
    const { inst } = fake({ view: none() })
    open(inst)
    const region = await section()
    const button = await within(region).findByRole('button', { name: 'Check now' })
    expect(button).toBeEnabled()
    expect(region).not.toHaveTextContent(/Loading(\.\.\.|…)/)
    expect(inst.indexRefresh).not.toHaveBeenCalled()
    fireEvent.click(button)
    await waitFor(() => expect(inst.indexRefresh).toHaveBeenCalledTimes(1))
  })

  it('off: one line, no rows, no button, no switch, no offers; file install stays', async () => {
    const { inst } = fake({
      rows: [installedRow(ALPHA, 'Alpha')],
      view: indexView({ state: 'off', fetchedAt: undefined }),
    })
    open(inst)
    const region = await section()
    expect(await within(region).findByText(OFF_LINE)).toBeInTheDocument()
    await card(ALPHA)
    expect(region.querySelector('[data-plugin-listed]')).toBeNull()
    expect(within(region).queryByRole('button')).toBeNull()
    expect(within(region).queryByRole('switch')).toBeNull()
    expect(screen.queryByRole('button', { name: /^Update to/ })).toBeNull()
    expect(screen.getByRole('button', { name: 'Install from file' })).toBeEnabled()
    expect(inst.indexRefresh).not.toHaveBeenCalled()
  })

  it('off: a record the cached list blocked still says so and cannot be turned on', async () => {
    const { inst } = fake({
      rows: [installedRow(ALPHA, 'Alpha', { enabled: false, blocked: { reason: 'It deletes models.' } })],
      view: indexView({ state: 'off', fetchedAt: undefined }),
    })
    open(inst)
    const li = await card(ALPHA)
    expect(li).toHaveTextContent(BLOCKED_LINE)
    expect(within(li).getByRole('switch', { name: 'Turn Alpha on or off' })).toBeDisabled()
  })
})

describe('installed plugins: the I50 lines and buttons', () => {
  function withCard(theOffer: IndexOffer, over: Partial<Installed> = {}, extra: Parameters<typeof installedRow>[3] = {}, previousBlocked = false) {
    return fake({
      rows: [installedRow(ALPHA, 'Alpha', over, extra)],
      view: indexView({
        // Not a Shop plugin: an installed one is shown whatever it says.
        plugins: [listedPlugin(ALPHA, 'Alpha', { offer: theOffer })],
        installed: [{ id: ALPHA, offer: theOffer, previousBlocked }],
        updates: theOffer.kind === 'update' || theOffer.kind === 'replace' ? 1 : 0,
      }),
    })
  }
  const blocked = { blocked: { reason: 'It deletes models.', version: '1.0.0' } }

  it('shows each installed plugin with its name and version, above Get plugins', async () => {
    const { inst } = withCard(offer('current'))
    open(inst)
    const li = await card(ALPHA)
    expect(li).toHaveTextContent('Alpha')
    expect(li).toHaveTextContent('1.0.0')
    const region = await section()
    expect(region.contains(li)).toBe(false)
  })

  it('Update: an "Update to <version>" button that stages it', async () => {
    const { inst } = withCard(offer('update', { version: '1.2.0' }))
    open(inst)
    const li = await card(ALPHA)
    fireEvent.click(await within(li).findByRole('button', { name: 'Update to 1.2.0' }))
    await waitFor(() => expect(inst.stageIndex).toHaveBeenCalledWith(ALPHA, '1.2.0'))
    expect(await screen.findByRole('dialog', { name: /Install|Update|Alpha/ })).toBeInTheDocument()
  })

  it('Replace: the blocked line and an "Install <version>" button', async () => {
    const { inst } = withCard(offer('replace', { version: '1.1.0', reason: 'It deletes models.' }), blocked)
    open(inst)
    const li = await card(ALPHA)
    const button = await within(li).findByRole('button', { name: 'Install 1.1.0' })
    expect(within(li).getAllByText(BLOCKED_LINE).length).toBeGreaterThan(0)
    fireEvent.click(button)
    await waitFor(() => expect(inst.stageIndex).toHaveBeenCalledWith(ALPHA, '1.1.0'))
  })

  it('Blocked: the line, no install button, and the switch only turns off', async () => {
    const { inst } = withCard(offer('blocked', { reason: 'It deletes models.' }), blocked)
    open(inst)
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
    open(inst)
    const li = await card(ALPHA)
    expect(within(li).getByRole('switch', { name: 'Turn Alpha on or off' })).toBeDisabled()
    expect(inst.setEnabled).not.toHaveBeenCalled()
  })

  it('NeedsPlugin: says which version needs which plugins', async () => {
    const { inst } = withCard(offer('needsPlugin', { version: '1.2.0', needsPlugins: [{ id: 'com.example.base', name: 'Base', range: '^1' }] }))
    open(inst)
    const li = await card(ALPHA)
    await waitFor(() => expect(li).toHaveTextContent('Version 1.2.0 needs Base.'))
    expect(within(li).queryByRole('button', { name: /^Update to/ })).toBeNull()
  })

  it('Current with a newer version: says it needs a newer Hew', async () => {
    const { inst } = withCard(offer('current', { newer: '2.0.0' }))
    open(inst)
    const li = await card(ALPHA)
    await waitFor(() => expect(li).toHaveTextContent('Version 2.0.0 needs a newer Hew.'))
  })

  it('Unlisted: an install from the list says so, an install from a file does not', async () => {
    const { inst } = fake({
      rows: [installedRow(ALPHA, 'Alpha'), installedRow(BETA, 'Beta', { source: { kind: 'file', name: 'b.hewplugin' } })],
      view: indexView({
        installed: [
          { id: ALPHA, offer: offer('unlisted'), previousBlocked: false },
          { id: BETA, offer: offer('unlisted'), previousBlocked: false },
        ],
      }),
    })
    open(inst)
    const li = await card(ALPHA)
    await waitFor(() => expect(li).toHaveTextContent('No longer on the Hew plugin list.'))
    expect(await card(BETA)).not.toHaveTextContent('No longer on the Hew plugin list.')
  })

  it('Roll back asks first, in the pane’s words, then goes back', async () => {
    const { inst } = withCard(offer('current'), { version: '1.2.0' }, { previous_version: '1.1.0' })
    const previous = vi.fn(async (id: string) => ({
      installed: installedRecord(id, { version: '1.1.0' }),
      manifest: { id, name: 'Alpha', version: '1.1.0', permissions: ['model.read'] },
    }))
    Object.assign(inst, { previous })
    open(inst)
    const li = await card(ALPHA)
    fireEvent.click(within(li).getByRole('button', { name: 'Roll back to 1.1.0' }))
    const ask = await screen.findByRole('group', { name: 'Go back to 1.1.0?' })
    fireEvent.click(within(ask).getByRole('button', { name: 'Keep this version' }))
    expect(inst.rollback).not.toHaveBeenCalled()
    fireEvent.click(within(li).getByRole('button', { name: 'Roll back to 1.1.0' }))
    fireEvent.click(within(await screen.findByRole('group', { name: 'Go back to 1.1.0?' })).getByRole('button', { name: 'Roll back' }))
    await waitFor(() => expect(inst.rollback).toHaveBeenCalledWith(ALPHA, expect.any(String)))
  })

  it('previousBlocked: Roll back is disabled and names the version', async () => {
    const { inst } = withCard(offer('current'), { version: '1.2.0' }, { previous_version: '1.1.0' }, true)
    open(inst)
    const li = await card(ALPHA)
    await waitFor(() => expect(li).toHaveTextContent('The Hew plugin list blocked version 1.1.0.'))
    expect(within(li).getByRole('button', { name: 'Roll back to 1.1.0' })).toBeDisabled()
  })
})

describe('turning on and removing use the web’s sheets (I55, I56)', () => {
  const one = (over: Partial<Installed> = {}) => fake({ rows: [installedRow(ALPHA, 'Alpha', over)] })

  it('turning on asks first; Cancel changes nothing', async () => {
    const { inst } = one({ enabled: false })
    open(inst)
    const box = within(await card(ALPHA)).getByRole('switch', { name: 'Turn Alpha on or off' })
    fireEvent.click(box)
    const dialog = await screen.findByRole('dialog', { name: 'Turn on this plugin?' })
    expect(inst.setEnabled).not.toHaveBeenCalled()
    fireEvent.click(within(dialog).getByRole('button', { name: 'Cancel' }))
    expect(screen.queryByRole('dialog', { name: 'Turn on this plugin?' })).toBeNull()
    expect(inst.setEnabled).not.toHaveBeenCalled()
    fireEvent.click(box)
    fireEvent.click(within(await screen.findByRole('dialog', { name: 'Turn on this plugin?' })).getByRole('button', { name: 'Turn On' }))
    await waitFor(() => expect(inst.setEnabled).toHaveBeenCalledWith(ALPHA, true, expect.any(String)))
  })

  it('a refused turn-on is said', async () => {
    const { inst } = one({ enabled: false })
    inst.setEnabled.mockRejectedValue(new PluginError('install_blocked', 'The Hew plugin list blocked this plugin: It deletes models.'))
    open(inst)
    fireEvent.click(within(await card(ALPHA)).getByRole('switch', { name: 'Turn Alpha on or off' }))
    fireEvent.click(within(await screen.findByRole('dialog', { name: 'Turn on this plugin?' })).getByRole('button', { name: 'Turn On' }))
    expect(await screen.findByRole('alert')).toHaveTextContent(BLOCKED_LINE)
  })

  it('Uninstall asks first, then removes', async () => {
    const { inst } = one()
    open(inst)
    const li = await card(ALPHA)
    fireEvent.click(within(li).getByRole('button', { name: 'Uninstall' }))
    const ask = screen.getByRole('group', { name: 'Uninstall Alpha?' })
    fireEvent.click(within(ask).getByRole('button', { name: 'Keep it' }))
    expect(inst.uninstall).not.toHaveBeenCalled()
    fireEvent.click(within(li).getByRole('button', { name: 'Uninstall' }))
    fireEvent.click(within(screen.getByRole('group', { name: 'Uninstall Alpha?' })).getByRole('button', { name: 'Uninstall' }))
    await waitFor(() => expect(inst.uninstall).toHaveBeenCalledWith(ALPHA))
  })

  it('shows the refusal to remove a plugin another one requires', async () => {
    const { inst } = one()
    inst.uninstall.mockRejectedValue(new PluginError('dependency_missing', 'Other plugins still need it: com.example.top.'))
    open(inst)
    const li = await card(ALPHA)
    fireEvent.click(within(li).getByRole('button', { name: 'Uninstall' }))
    fireEvent.click(within(screen.getByRole('group', { name: 'Uninstall Alpha?' })).getByRole('button', { name: 'Uninstall' }))
    expect(await screen.findByRole('alert')).toHaveTextContent('Other plugins still need it: com.example.top.')
  })

  it('an unreadable install can be removed', async () => {
    const { inst } = fake({ rows: [{ kind: 'unreadable', id: ALPHA, reason: 'record format 2' }] })
    open(inst)
    const li = await card(ALPHA)
    fireEvent.click(within(li).getByRole('button', { name: 'Uninstall' }))
    fireEvent.click(within(screen.getByRole('group', { name: `Uninstall ${ALPHA}?` })).getByRole('button', { name: 'Uninstall' }))
    await waitFor(() => expect(inst.uninstall).toHaveBeenCalledWith(ALPHA))
  })
})

describe('installing from the list (I51)', () => {
  const view = () => indexView({ plugins: [alpha()] })

  async function press() {
    fireEvent.click(within(await listedRow(ALPHA)).getByRole('button', { name: 'Install' }))
    return screen.findByRole('dialog', { name: /^(?!Plugins$)/ })
  }

  it('shows the consent sheet and commits only on Install, turning nothing on by itself', async () => {
    const f = fake({ view: view() })
    open(f.inst)
    const dialog = await press()
    expect(dialog).toHaveTextContent('From the Hew plugin list')
    expect(f.inst.commit).not.toHaveBeenCalled()
    const asked = f.inst.indexView.mock.calls.length
    fireEvent.click(within(dialog).getByRole('button', { name: 'Install' }))
    await waitFor(() => expect(f.inst.commit).toHaveBeenCalledWith('tok', true))
    expect(f.inst.setEnabled).not.toHaveBeenCalled()
    f.change({ rows: [installedRow(ALPHA, 'Alpha')] })
    await card(ALPHA)
    await waitFor(() => expect(f.inst.indexView.mock.calls.length).toBeGreaterThan(asked))
    await waitFor(async () => expect((await section()).querySelector(`[data-plugin-listed="${ALPHA}"]`)).toBeNull())
  })

  it('Cancel drops the pending install', async () => {
    const { inst } = fake({ view: view() })
    open(inst)
    fireEvent.click(within(await press()).getByRole('button', { name: 'Cancel' }))
    await waitFor(() => expect(inst.commit).toHaveBeenCalledWith('tok', false))
  })

  it('shows a refused download as its text and no consent sheet', async () => {
    const { inst } = fake({ view: view() })
    inst.stageIndex.mockRejectedValue(new PluginError('install_hash_mismatch', 'The download did not match the plugin list. Try again later.'))
    open(inst)
    fireEvent.click(within(await listedRow(ALPHA)).getByRole('button', { name: 'Install' }))
    expect(await screen.findByText('The download did not match the plugin list. Try again later.')).toBeInTheDocument()
    expect(screen.getAllByRole('dialog')).toHaveLength(1)
  })

  it('reads the view again when the version is no longer there', async () => {
    const f = fake({ view: view() })
    f.inst.stageIndex.mockImplementation(async () => {
      f.setView(indexView())
      throw new PluginError('install_not_on_list', 'This version is no longer available.')
    })
    open(f.inst)
    fireEvent.click(within(await listedRow(ALPHA)).getByRole('button', { name: 'Install' }))
    expect(await screen.findByText('This version is no longer available.')).toBeInTheDocument()
    await waitFor(async () => expect((await section()).querySelector(`[data-plugin-listed="${ALPHA}"]`)).toBeNull())
  })
})

describe('busy (I49)', () => {
  const view = () =>
    indexView({
      plugins: [alpha(), inShop(BETA, 'Beta')],
      installed: [
        { id: 'com.example.old', offer: offer('update', { version: '2.0.0' }), previousBlocked: false },
        { id: 'com.example.bad', offer: offer('replace', { version: '3.0.0', reason: 'No.' }), previousBlocked: false },
      ],
      updates: 2,
    })
  const rows = () => [installedRow('com.example.old', 'Old'), installedRow('com.example.bad', 'Bad', { blocked: { reason: 'No.' } })]

  async function expectAllDisabled() {
    const region = await section()
    const other = within(await listedRow(BETA)).getByRole('button', { name: 'Install' })
    await waitFor(() => expect(other).toBeDisabled())
    expect(within(region).getByRole('button', { name: 'Refresh' })).toBeDisabled()
    expect(within(await card('com.example.old')).getByRole('button', { name: 'Update to 2.0.0' })).toBeDisabled()
    expect(within(await card('com.example.bad')).getByRole('button', { name: 'Install 3.0.0' })).toBeDisabled()
  }

  it('disables every Install, Update, Replace and Refresh while a stage runs', async () => {
    const { inst } = fake({ rows: rows(), view: view() })
    inst.stageIndex.mockImplementation(() => new Promise<PendingView>(() => undefined))
    open(inst)
    fireEvent.click(within(await listedRow(ALPHA)).getByRole('button', { name: 'Install' }))
    await expectAllDisabled()
  })

  it('and while the commit runs', async () => {
    const { inst } = fake({ rows: rows(), view: view() })
    inst.commit.mockImplementation(() => new Promise<Installed | null>(() => undefined))
    open(inst)
    fireEvent.click(within(await listedRow(ALPHA)).getByRole('button', { name: 'Install' }))
    fireEvent.click(within(await screen.findByRole('dialog', { name: /^(?!Plugins$)/ })).getByRole('button', { name: 'Install' }))
    await waitFor(() => expect(inst.commit).toHaveBeenCalled())
    await expectAllDisabled()
  })
})

describe('Install from file (I55)', () => {
  function pointer(coarse: boolean) {
    vi.stubGlobal('matchMedia', (query: string) => ({
      matches: coarse ? query.includes('coarse') : query.includes('fine'),
      media: query,
      addEventListener: () => {},
      removeEventListener: () => {},
      addListener: () => {},
      removeListener: () => {},
    }))
  }

  const input = () => screen.getByLabelText('Plugin package') as HTMLInputElement
  const pick = (name: string) => {
    const file = new File(['x'], name)
    fireEvent.change(input(), { target: { files: [file] } })
    return file
  }

  async function ready(coarse: boolean) {
    pointer(coarse)
    const f = fake()
    open(f.inst)
    await sheet()
    expect(screen.getByRole('button', { name: 'Install from file' })).toBeEnabled()
    return f.inst
  }

  it('the button opens the file input', async () => {
    await ready(false)
    const click = vi.spyOn(input(), 'click').mockImplementation(() => undefined)
    fireEvent.click(screen.getByRole('button', { name: 'Install from file' }))
    expect(click).toHaveBeenCalledTimes(1)
  })

  it('filters by extension with a fine pointer', async () => {
    await ready(false)
    expect(input().getAttribute('accept')).toBe('.hewplugin')
  })

  it('has no accept filter with a coarse pointer', async () => {
    await ready(true)
    expect(input().hasAttribute('accept')).toBe(false)
  })

  it.each(['one.hewplugin', 'ONE.HEWPLUGIN'])('stages %s and shows the consent sheet', async (name) => {
    const inst = await ready(true)
    const file = pick(name)
    await waitFor(() => expect(inst.stageFile).toHaveBeenCalledWith(file))
    expect(await screen.findByRole('dialog', { name: /^(?!Plugins$)/ })).toBeInTheDocument()
  })

  it('stages a file with any other name: the package reader judges it', async () => {
    const inst = await ready(true)
    const file = pick('download (1).zip')
    await waitFor(() => expect(inst.stageFile).toHaveBeenCalledWith(file))
    expect(await screen.findByRole('dialog', { name: /^(?!Plugins$)/ })).toBeInTheDocument()
  })

  it('shows what stageFile refuses as its text', async () => {
    const inst = await ready(true)
    inst.stageFile.mockRejectedValue(new PluginError('install_package_unreadable', 'Hew cannot read this plugin package.'))
    const file = pick('notes.txt')
    expect(await screen.findByRole('alert')).toHaveTextContent('Hew cannot read this plugin package.')
    expect(inst.stageFile).toHaveBeenCalledWith(file)
  })
})

describe('the update count the sheet writes (I53)', () => {
  const updating = () => indexView({ installed: [{ id: ALPHA, offer: offer('update', { version: '1.2.0' }), previousBlocked: false }], updates: 1 })

  it('writes the count, and again after the store changes', async () => {
    const f = fake({ rows: [installedRow(ALPHA, 'Alpha')], view: updating() })
    open(f.inst)
    await waitFor(() => expect(localStorage.getItem('hew.plugin.updates')).toBe('1'))
    f.change({ view: indexView() })
    await waitFor(() => expect(localStorage.getItem('hew.plugin.updates')).toBe('0'))
  })

  it('writes zero while the list is off', async () => {
    localStorage.setItem('hew.plugin.updates', '2')
    open(fake({ view: indexView({ state: 'off' }) }).inst)
    await waitFor(() => expect(localStorage.getItem('hew.plugin.updates')).toBe('0'))
  })
})

// What a press does after `install_not_on_list` (I31): one fetch of the list,
// then one retry or a disabled button. Both screens share `stageListed`.
const GONE = 'This version is no longer available.'
const notOnList = () => new PluginError('install_not_on_list', GONE)

const listAt = (version: string, theOffer: IndexOffer = offer('install', { version })) =>
  indexView({ plugins: [inShop(ALPHA, 'Alpha', { version, offer: theOffer })] })
const cardAt = (kind: 'update' | 'replace', version: string) =>
  indexView({
    plugins: [inShop(ALPHA, 'Alpha', { version, offer: offer(kind, { version }) })],
    installed: [{ id: ALPHA, offer: offer(kind, { version }), previousBlocked: false }],
    updates: 1,
  })
const NEEDS_BASE = offer('needsPlugin', { version: '1.2.0', needsPlugins: [{ id: 'com.example.base', name: 'Base', range: '^1' }] })
const CARD_LABEL = { update: (v: string) => `Update to ${v}`, replace: (v: string) => `Install ${v}` }

describe('a version the list no longer has (I31)', () => {
  function mount(initial: { rows?: Listed[]; view?: IndexView }) {
    const f = fake(initial)
    open(f.inst)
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
    expect(await screen.findByRole('dialog', { name: /^(?!Plugins$)/ })).toBeInTheDocument()
    expect(f.inst.indexRefresh).toHaveBeenCalledTimes(1)
    expect(screen.queryByText(GONE)).toBeNull()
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
    expect(screen.getAllByRole('dialog')).toHaveLength(1)
  })

  it.each(['update', 'replace'] as const)('a changed offer on an installed card (%s) is staged once more', async (kind) => {
    const f = mount({ rows: [installedRow(ALPHA, 'Alpha')], view: cardAt(kind, '1.2.0') })
    f.inst.stageIndex.mockRejectedValueOnce(notOnList())
    f.inst.indexRefresh.mockImplementation(async () => f.setView(cardAt(kind, '1.3.0')))
    fireEvent.click(await within(await card(ALPHA)).findByRole('button', { name: CARD_LABEL[kind]('1.2.0') }))
    await waitFor(() => expect(f.inst.stageIndex).toHaveBeenCalledTimes(2))
    expect(f.inst.stageIndex).toHaveBeenLastCalledWith(ALPHA, '1.3.0')
    expect(await screen.findByRole('dialog', { name: /^(?!Plugins$)/ })).toBeInTheDocument()
  })

  it('an unchanged offer disables the row with its line, and a re-read keeps it so', async () => {
    const f = await pressUnchanged()
    expect(f.inst.stageIndex).toHaveBeenCalledTimes(1)
    expect(screen.getAllByRole('dialog')).toHaveLength(1)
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
