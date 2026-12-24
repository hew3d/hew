// The Hew plugin list view of the Library window's Plugins side
// (LIBRARY-PLUGINS-SIDE.md D19, D24 listed half, D28 to D30): its header,
// notice strip, rows and tiles, detail pane, footer, search and keys; and the
// behavior of `PluginsPane.index.test.tsx` told through `PluginsSide`
// (INDEX-PLAN I42, I49 to I53, I56). A listed row or tile is
// `[data-plugin-listed=id]`; the badge on it is a mark, and the button that
// updates is in the detail pane.

import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest'
import { act, cleanup, fireEvent, render, screen, waitFor, within } from '@testing-library/react'
import * as LogStore from '../log/LogStore'
import { requiresPreview } from '../test/requiresPreview'
import { i18n } from '@lingui/core'
import { msg } from '@lingui/core/macro'
import { activateLocale } from '../i18n/activate'
import { getCheckSources, setCheckSources } from '../settings/checkSources'
import { ConsentSheet } from './ConsentSheet'
import { installedRecord, installedRow, indexView, listedPlugin, MINUTE, offer } from './indexViewKit'
import { permissionText } from './permissionCopy'
import { PluginError } from './pluginError'
import {
  center,
  escapes,
  footer,
  isLocked,
  mountSide,
  openDetails,
  pane,
  press,
  releaseKeys,
  rowById,
  search,
  selectPlugin,
  sidebar,
  sideRow,
  type,
} from './pluginsSideKit'
import type { ConsentPayload, IndexOffer, IndexPlugin, IndexView, Installed, Listed, PendingView, PluginInstaller } from './types'

beforeEach((ctx) => requiresPreview(ctx, 'plugins'))
beforeEach(() => LogStore.clear())
beforeEach(() => localStorage.clear())
afterEach(() => {
  cleanup()
  releaseKeys()
  vi.restoreAllMocks()
  localStorage.clear()
})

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

/** Mounts the side and opens the plugin list view. */
const HEW_PLUGIN_LIST = msg`Hew plugin list`

function show(inst: PluginInstaller) {
  const r = mountSide({ installer: inst })
  // Looked up through the catalog, so the row is found under any active language.
  fireEvent.click(sideRow(i18n._(HEW_PLUGIN_LIST)))
  return r
}

const GET_PLUGINS = msg`Get plugins`
const section = async () => within(center()).findByRole('region', { name: i18n._(GET_PLUGINS) })

async function listedRow(id: string): Promise<HTMLElement> {
  const region = await section()
  return waitFor(() => {
    const row = region.querySelector<HTMLElement>(`[data-plugin-listed="${id}"]`)
    expect(row).not.toBeNull()
    return row!
  })
}

const listedIds = (): string[] => Array.from(center().querySelectorAll('[data-plugin-listed]'), (el) => el.getAttribute('data-plugin-listed') ?? '')
const chosen = (): string[] => Array.from(center().querySelectorAll('[data-plugin-listed][aria-selected="true"]'), (el) => el.getAttribute('data-plugin-listed') ?? '')

/** Clicks the listed row or tile; answers the detail pane. */
async function selectListed(id: string): Promise<HTMLElement> {
  fireEvent.click(await listedRow(id))
  return pane()
}

const chip = (name: 'All' | 'Not installed') => within(within(center()).getByRole('group', { name: 'Show' })).getByRole('button', { name })
const viewButton = (name: 'Grid view' | 'List view') => within(within(center()).getByRole('group', { name: 'View' })).getByRole('button', { name })
const form = () => center().querySelector('[data-plugin-form]')?.getAttribute('data-plugin-form')

/** No button on `el` can start an install. */
function expectNoWayToInstall(el: HTMLElement): void {
  for (const button of within(el).queryAllByRole('button', { name: /^(Install|Update)/ })) expect(button).toBeDisabled()
}

const ALPHA = 'com.example.alpha'
const BETA = 'com.example.beta'
const alpha = (over: Partial<IndexPlugin> = {}) => listedPlugin(ALPHA, 'Alpha', over)

/** One listed plugin whose installed copy the list answers `theOffer` for. */
function installedAs(theOffer: IndexOffer, rows: Listed[] = [installedRow(ALPHA, 'Alpha')]) {
  return fake({
    rows,
    view: indexView({
      plugins: [alpha({ offer: theOffer })],
      installed: [{ id: ALPHA, offer: theOffer, previousBlocked: false }],
      updates: theOffer.kind === 'update' || theOffer.kind === 'replace' ? 1 : 0,
    }),
  })
}

describe('the view: header, rows and tiles (D19)', () => {
  const two = () =>
    fake({
      rows: [installedRow(BETA, 'Beta')],
      view: indexView({
        plugins: [alpha(), listedPlugin(BETA, 'Beta', { offer: offer('current') })],
        installed: [{ id: BETA, offer: offer('current'), previousBlocked: false }],
      }),
    })

  it('has the title, the All and Not installed chips and the two forms; no switch', async () => {
    show(two().inst)
    await listedRow(ALPHA)
    const region = await section()
    expect(within(region).getByRole('heading', { name: 'Hew plugin list' })).toBeInTheDocument()
    expect(chip('All')).toHaveAttribute('aria-pressed', 'true')
    expect(chip('Not installed')).toHaveAttribute('aria-pressed', 'false')
    expect(viewButton('Grid view')).toBeInTheDocument()
    // The check switch is in Settings > Plugins.
    expect(screen.queryByRole('switch', { name: /Check the plugin list/ })).toBeNull()
  })

  it('Not installed hides the installed ones; All brings them back', async () => {
    show(two().inst)
    await listedRow(BETA)
    expect(listedIds()).toEqual([ALPHA, BETA])
    fireEvent.click(chip('Not installed'))
    expect(chip('Not installed')).toHaveAttribute('aria-pressed', 'true')
    expect(listedIds()).toEqual([ALPHA])
    fireEvent.click(chip('All'))
    expect(listedIds()).toEqual([ALPHA, BETA])
  })

  it('with everything installed, All shows it and Not installed says one line', async () => {
    const theOffer = offer('current')
    show(installedAs(theOffer).inst)
    await listedRow(ALPHA)
    expect(center()).not.toHaveTextContent('Every listed plugin is installed.')
    fireEvent.click(chip('Not installed'))
    expect(listedIds()).toEqual([])
    expect(within(center()).getByText('No plugins here.')).toBeInTheDocument()
    expect(center()).not.toHaveTextContent('Every listed plugin is installed.')
  })

  it('searches name, description and author, and names a search that matched nothing', async () => {
    const { inst } = fake({
      view: indexView({
        plugins: [
          alpha({ description: 'Lists every board.', author: { name: 'Ana Ruiz' } }),
          listedPlugin(BETA, 'Beta', { description: 'Builds stairs.', author: { name: 'Bo Chen' } }),
        ],
      }),
    })
    show(inst)
    await listedRow(BETA)
    for (const [text, expected] of [
      ['alp', [ALPHA]],
      ['STAIRS', [BETA]],
      ['ana ru', [ALPHA]],
    ] as const) {
      type(text)
      expect(listedIds()).toEqual(expected)
    }
    type('zebra')
    expect(listedIds()).toEqual([])
    expect(within(center()).getByText('No plugins match “zebra”.')).toBeInTheDocument()
  })

  it('starts as a grid, and remembers the choice for the list alone', async () => {
    localStorage.setItem('hew.library.view', 'list')
    show(two().inst)
    await listedRow(ALPHA)
    expect(form()).toBe('grid')
    expect(viewButton('Grid view')).toHaveAttribute('aria-pressed', 'true')
    fireEvent.click(viewButton('List view'))
    expect(form()).toBe('list')
    expect(viewButton('List view')).toHaveAttribute('aria-pressed', 'true')
    expect(localStorage.getItem('hew.plugins.view.list')).toBe('list')
    expect(localStorage.getItem('hew.plugins.view.installed')).toBeNull()
    expect(localStorage.getItem('hew.library.view')).toBe('list')
    // The Installed view keeps its own, and coming back keeps this one.
    fireEvent.click(sideRow('All'))
    fireEvent.click(viewButton('Grid view'))
    fireEvent.click(sideRow('Hew plugin list'))
    expect(form()).toBe('list')
    cleanup()
    show(two().inst)
    await listedRow(ALPHA)
    expect(form()).toBe('list')
  })

  it.each(['grid', 'list'] as const)('a %s entry: name, version, by-line and its right-hand state', async (which) => {
    localStorage.setItem('hew.plugins.view.list', which)
    show(two().inst)
    const a = await listedRow(ALPHA)
    for (const text of ['Alpha', '1.2.0', 'By Alpha Author · MIT']) expect(a).toHaveTextContent(text)
    expect(within(a).getByRole('button', { name: 'Install' })).toBeEnabled()
    expect(within(a).queryByText('Installed')).toBeNull()
    const b = await listedRow(BETA)
    expect(within(b).getByText('Installed')).toBeInTheDocument()
    expect(within(b).queryByRole('button', { name: 'Install' })).toBeNull()
    // The description is on tiles only.
    if (which === 'grid') expect(a).toHaveTextContent('Alpha does things.')
    else expect(a).not.toHaveTextContent('Alpha does things.')
  })
})

// Every kind `offerOf` can return, as the right-hand state of an entry and as
// the action in the detail pane.
describe.each(['grid', 'list'] as const)('the right-hand state by offer, %s (D19)', (which) => {
  beforeEach(() => localStorage.setItem('hew.plugins.view.list', which))

  it('install: an Install button', async () => {
    const { inst } = fake({ view: indexView({ plugins: [alpha()] }) })
    show(inst)
    expect(within(await listedRow(ALPHA)).getByRole('button', { name: 'Install' })).toBeEnabled()
    const p = await selectListed(ALPHA)
    expect(within(p).getByRole('button', { name: 'Install' })).toBeEnabled()
  })

  it('update: an "Update {v}" mark on the entry, "Update to {v}" in the pane', async () => {
    const f = installedAs(offer('update', { version: '2.0.0' }))
    show(f.inst)
    const row = await listedRow(ALPHA)
    await waitFor(() => expect(row).toHaveTextContent(/Update 2\.0\.0/))
    expect(within(row).queryByRole('button', { name: /^(Update|Install)/ })).toBeNull()
    const p = await selectListed(ALPHA)
    fireEvent.click(within(p).getByRole('button', { name: 'Update to 2.0.0' }))
    await waitFor(() => expect(f.inst.stageIndex).toHaveBeenCalledWith(ALPHA, '2.0.0'))
    expect(await screen.findByRole('dialog')).toBeInTheDocument()
  })

  it('replace: an "Install {v}" mark on the entry, the button in the pane', async () => {
    const f = installedAs(offer('replace', { version: '1.1.0', reason: 'It deletes models.' }))
    show(f.inst)
    const row = await listedRow(ALPHA)
    await waitFor(() => expect(row).toHaveTextContent(/Install 1\.1\.0/))
    expect(within(row).queryByRole('button', { name: /^(Update|Install)/ })).toBeNull()
    const p = await selectListed(ALPHA)
    fireEvent.click(within(p).getByRole('button', { name: 'Install 1.1.0' }))
    await waitFor(() => expect(f.inst.stageIndex).toHaveBeenCalledWith(ALPHA, '1.1.0'))
  })

  it('current: an "Installed" mark, and nothing to press', async () => {
    show(installedAs(offer('current')).inst)
    const row = await listedRow(ALPHA)
    expect(within(row).getByText('Installed')).toBeInTheDocument()
    expect(within(row).queryByRole('button', { name: /^(Update|Install)/ })).toBeNull()
    expectNoWayToInstall(await selectListed(ALPHA))
  })

  it('current with a newer version: "Installed", and the pane says it needs a newer Hew', async () => {
    show(installedAs(offer('current', { newer: '2.0.0' })).inst)
    const row = await listedRow(ALPHA)
    expect(within(row).getByText('Installed')).toBeInTheDocument()
    const p = await selectListed(ALPHA)
    expect(p).toHaveTextContent('Version 2.0.0 needs a newer Hew.')
    expectNoWayToInstall(p)
  })

  it('unlisted: an installed copy keeps its "Installed" mark', async () => {
    show(installedAs(offer('unlisted')).inst)
    expect(within(await listedRow(ALPHA)).getByText('Installed')).toBeInTheDocument()
    expectNoWayToInstall(await selectListed(ALPHA))
  })

  it.each(['unlisted', 'current'] as const)('%s with no installed copy: nothing to press', async (kind) => {
    const { inst } = fake({ view: indexView({ plugins: [alpha({ offer: offer(kind) })] }) })
    show(inst)
    expectNoWayToInstall(await listedRow(ALPHA))
    expectNoWayToInstall(await selectListed(ALPHA))
  })

  const refused: [string, IndexOffer, string | RegExp][] = [
    ['needsHew with a range', offer('needsHew', { needsHew: '>=9.0.0' }), /Needs Hew >=9\.0\.0\. This is Hew \S+\./],
    ['needsHew without a range', offer('needsHew'), /Needs a newer Hew\./],
    [
      'needsPlugin',
      offer('needsPlugin', {
        version: '1.2.0',
        needsPlugins: [
          { id: 'com.example.base', name: 'Base', range: '^1' },
          { id: 'com.example.core', name: 'Core', range: '^2' },
        ],
      }),
      /Needs Base, Core\. Install that first\./,
    ],
    ['unreadable', offer('unreadable'), /Hew cannot read the installed copy\. Remove it first\./],
  ]

  it.each(refused)('%s: a line says why on the entry; the pane\'s Install is disabled', async (name, theOffer, line) => {
    const { inst } = fake({
      rows: name === 'unreadable' ? [{ kind: 'unreadable', id: ALPHA, reason: 'record format 2' }] : [],
      view: indexView({ plugins: [alpha({ offer: theOffer })] }),
    })
    show(inst)
    const row = await listedRow(ALPHA)
    expect(row).toHaveTextContent(line)
    expectNoWayToInstall(row)
    const p = await selectListed(ALPHA)
    expect(p).toHaveTextContent(line)
    expect(within(p).getByRole('button', { name: 'Install' })).toBeDisabled()
  })

  it('unreadable with the list counting it installed: the line, nothing to press', async () => {
    const f = installedAs(offer('unreadable'), [{ kind: 'unreadable', id: ALPHA, reason: 'record format 2' }])
    show(f.inst)
    const row = await listedRow(ALPHA)
    expect(row).toHaveTextContent('Hew cannot read the installed copy. Remove it first.')
    expectNoWayToInstall(row)
  })

  const BLOCKED = 'The Hew plugin list blocked this plugin: It deletes models.'
  const link = 'https://example.com/why'

  it('blocked: no button, the reason and the link', async () => {
    const { inst } = fake({ view: indexView({ plugins: [alpha({ offer: offer('blocked', { reason: 'It deletes models.', link }) })] }) })
    show(inst)
    const row = await listedRow(ALPHA)
    expect(row).toHaveTextContent(BLOCKED)
    expect(within(row).getByRole('link')).toHaveAttribute('href', link)
    expect(within(row).queryByRole('button', { name: /^(Update|Install)/ })).toBeNull()
    const p = await selectListed(ALPHA)
    expect(p).toHaveTextContent(BLOCKED)
    expect(within(p).getByRole('link', { name: 'Why it was blocked' })).toHaveAttribute('href', link)
    expect(within(p).queryByRole('button', { name: /^(Update|Install)/ })).toBeNull()
  })

  it('blocked and installed: still marked "Installed"; the pane says why', async () => {
    show(installedAs(offer('blocked', { reason: 'It deletes models.' })).inst)
    const row = await listedRow(ALPHA)
    expect(within(row).getByText('Installed')).toBeInTheDocument()
    const p = await selectListed(ALPHA)
    expect(p).toHaveTextContent(BLOCKED)
    expectNoWayToInstall(p)
  })
})

describe('selection and the detail pane (D24, listed)', () => {
  const full = () =>
    alpha({
      homepage: 'https://example.com/alpha',
      permissions: [{ name: 'model.read', text: 'Read the whole model' }],
      optional: [{ name: 'files', text: 'Pick and save files' }],
      warnings: ['It can change your model.'],
    })

  it('selects nothing when the view opens, and says so', async () => {
    const { inst } = fake({ view: indexView({ plugins: [alpha()] }) })
    show(inst)
    await listedRow(ALPHA)
    expect(chosen()).toEqual([])
    expect(within(pane()).getByText('Select a plugin to see what it can do.')).toBeInTheDocument()
    await selectListed(ALPHA)
    expect(chosen()).toEqual([ALPHA])
    expect(screen.queryByText('Select a plugin to see what it can do.')).toBeNull()
    fireEvent.click(sideRow('All'))
    fireEvent.click(sideRow('Hew plugin list'))
    expect(chosen()).toEqual([])
    expect(within(pane()).getByText('Select a plugin to see what it can do.')).toBeInTheDocument()
  })

  it('shows name, by-line, description, what it can do and the homepage', async () => {
    const { inst } = fake({ view: indexView({ plugins: [full()] }) })
    show(inst)
    const p = await selectListed(ALPHA)
    for (const text of ['Alpha', '1.2.0 · By Alpha Author · MIT', 'Alpha does things.', 'What it can do', 'Read the model: every object, component, material, tag, and attribute', 'May ask for later:', 'Ask you to pick files, and save files you choose', 'It can change your model.']) {
      expect(p).toHaveTextContent(text)
    }
    expect(within(p).getByRole('link', { name: 'Homepage' })).toHaveAttribute('href', 'https://example.com/alpha')
  })

  it('has no Homepage link without one, and says when it asks for nothing', async () => {
    const { inst } = fake({ view: indexView({ plugins: [alpha()] }) })
    show(inst)
    const p = await selectListed(ALPHA)
    expect(within(p).queryByRole('link', { name: 'Homepage' })).toBeNull()
    expect(p).toHaveTextContent('It asks for no permissions.')
    expect(p).not.toHaveTextContent('May ask for later:')
  })

  it('its Install stages what it shows', async () => {
    const { inst } = fake({ view: indexView({ plugins: [alpha()] }) })
    show(inst)
    fireEvent.click(within(await selectListed(ALPHA)).getByRole('button', { name: 'Install' }))
    await waitFor(() => expect(inst.stageIndex).toHaveBeenCalledWith(ALPHA, '1.2.0'))
    expect(await screen.findByRole('dialog')).toBeInTheDocument()
  })
})

describe('the footer and the notice read times in the app language (T2)', () => {
  beforeEach(async () => {
    await activateLocale('de')
  })
  afterEach(async () => {
    await activateLocale('en')
  })

  it('the footer\'s Last checked time is German, not the machine\'s locale', async () => {
    const fetchedAt = Date.now() - 2 * MINUTE
    const { inst } = fake({ view: indexView({ fetchedAt, plugins: [alpha()] }) })
    show(inst)
    await listedRow(ALPHA)
    expect(footer()).toHaveTextContent(new Date(fetchedAt).toLocaleString('de'))
  })

  it('the stale notice names the list\'s time in German', async () => {
    const fetchedAt = Date.now() - 11 * MINUTE
    const { inst } = fake({ view: indexView({ fetchedAt, stale: true, plugins: [alpha()] }) })
    show(inst)
    await listedRow(ALPHA)
    expect(await screen.findByRole('status')).toHaveTextContent(new Date(fetchedAt).toLocaleString('de'))
  })
})

describe('the footer and the lock (D29, D5)', () => {
  it('counts the listed and installed, says when it was checked, and shows the keys', async () => {
    const fetchedAt = Date.now() - 2 * MINUTE
    const theOffer = offer('current')
    const { inst } = fake({
      rows: [installedRow(ALPHA, 'Alpha')],
      view: indexView({
        fetchedAt,
        plugins: [alpha({ offer: theOffer }), listedPlugin(BETA, 'Beta')],
        installed: [{ id: ALPHA, offer: theOffer, previousBlocked: false }],
      }),
    })
    show(inst)
    await listedRow(BETA)
    // The locale's time may hold a narrow space, which the matcher folds.
    const when = new Date(fetchedAt).toLocaleString().replace(/\s+/g, ' ')
    expect(footer()).toHaveTextContent(`2 listed · 1 installed · Last checked ${when}`)
    expect(footer()).toHaveTextContent(/↵\s*Install\s*·\s*Esc\s*Close/)
  })

  it('holds the lock from a press on an entry to the sheet\'s end', async () => {
    const { inst } = fake({ view: indexView({ plugins: [alpha()] }) })
    show(inst)
    const row = await listedRow(ALPHA)
    expect(isLocked()).toBe(false)
    fireEvent.click(within(row).getByRole('button', { name: 'Install' }))
    const dialog = await screen.findByRole('dialog')
    expect(isLocked()).toBe(true)
    fireEvent.click(within(dialog).getByRole('button', { name: 'Cancel' }))
    await waitFor(() => expect(isLocked()).toBe(false))
  })
})

describe('keys on the plugin list (D30)', () => {
  const GAMMA = 'com.example.gamma'
  const three = () =>
    fake({
      view: indexView({ plugins: [alpha(), listedPlugin(BETA, 'Beta'), listedPlugin(GAMMA, 'Gamma')] }),
    })

  async function ready(f: ReturnType<typeof fake>, first = ALPHA) {
    show(f.inst)
    await listedRow(first)
    search().focus()
  }

  it('Down selects the first entry from the search box, then Down and Up move and stop at the ends', async () => {
    localStorage.setItem('hew.plugins.view.list', 'list')
    await ready(three())
    press('ArrowDown', search())
    expect(chosen()).toEqual([ALPHA])
    press('ArrowDown', search())
    press('ArrowDown', search())
    press('ArrowDown', search())
    expect(chosen()).toEqual([GAMMA])
    expect(pane()).toHaveTextContent('Gamma does things.')
    press('ArrowUp', search())
    expect(chosen()).toEqual([BETA])
  })

  it('Left and Right move through tiles, over what the search leaves', async () => {
    await ready(three())
    press('ArrowDown', search())
    ;(document.activeElement as HTMLElement).blur()
    press('ArrowRight', document.body)
    expect(chosen()).toEqual([BETA])
    press('ArrowLeft', document.body)
    expect(chosen()).toEqual([ALPHA])
    type('gamma')
    press('ArrowDown', search())
    expect(chosen()).toEqual([GAMMA])
  })

  it('Enter with nothing selected does nothing', async () => {
    const f = three()
    await ready(f)
    press('Enter', search())
    expect(f.inst.stageIndex).not.toHaveBeenCalled()
  })

  it('Enter runs Install on the selected plugin', async () => {
    const f = three()
    await ready(f)
    press('ArrowDown', search())
    press('ArrowDown', search())
    press('Enter', search())
    await waitFor(() => expect(f.inst.stageIndex).toHaveBeenCalledWith(BETA, '1.2.0'))
    expect(await screen.findByRole('dialog')).toBeInTheDocument()
  })

  it.each([
    ['update', '2.0.0'],
    ['replace', '1.1.0'],
  ] as const)('Enter runs the %s of an installed plugin', async (kind, version) => {
    const f = installedAs(offer(kind, { version, reason: 'No.' }))
    await ready(f)
    press('ArrowDown', search())
    press('Enter', search())
    await waitFor(() => expect(f.inst.stageIndex).toHaveBeenCalledWith(ALPHA, version))
  })

  it.each(['current', 'needsHew', 'needsPlugin', 'blocked', 'unlisted', 'unreadable'] as const)('Enter does nothing on a %s plugin', async (kind) => {
    const f = fake({ view: indexView({ plugins: [alpha({ offer: offer(kind, { version: '1.2.0' }) })] }) })
    await ready(f)
    press('ArrowDown', search())
    expect(chosen()).toEqual([ALPHA])
    press('Enter', search())
    await act(async () => {})
    expect(f.inst.stageIndex).not.toHaveBeenCalled()
    expect(screen.queryByRole('dialog')).toBeNull()
  })

  it('Enter does nothing while a stage runs', async () => {
    const f = three()
    f.inst.stageIndex.mockImplementation(() => new Promise<PendingView>(() => undefined))
    await ready(f)
    press('ArrowDown', search())
    press('Enter', search())
    await waitFor(() => expect(f.inst.stageIndex).toHaveBeenCalledTimes(1))
    press('ArrowDown', search())
    press('Enter', search())
    await act(async () => {})
    expect(f.inst.stageIndex).toHaveBeenCalledTimes(1)
  })

  it('a focused button keeps its own Enter', async () => {
    const f = three()
    await ready(f)
    press('ArrowDown', search())
    const refresh = within(await section()).getByRole('button', { name: 'Refresh' })
    refresh.focus()
    expect(press('Enter', refresh)).toBe(true)
    expect(f.inst.stageIndex).not.toHaveBeenCalled()
  })

  it.each(['list', 'grid'] as const)('Enter on a focused row installs that row and selects it, not the selected one (%s)', async (which) => {
    localStorage.setItem('hew.plugins.view.list', which)
    const f = three()
    await ready(f)
    await selectListed(ALPHA)
    const beta = await listedRow(BETA)
    beta.focus()
    press('Enter', beta)
    await waitFor(() => expect(f.inst.stageIndex).toHaveBeenCalled())
    expect(f.inst.stageIndex.mock.calls).toEqual([[BETA, '1.2.0']])
    expect(chosen()).toEqual([BETA])
  })

  it('Enter on a focused row with nothing to run selects it and runs nothing', async () => {
    const f = fake({ view: indexView({ plugins: [alpha(), listedPlugin(BETA, 'Beta', { offer: offer('current', { version: '1.2.0' }) })] }) })
    await ready(f)
    await selectListed(ALPHA)
    const beta = await listedRow(BETA)
    beta.focus()
    press('Enter', beta)
    await act(async () => {})
    expect(f.inst.stageIndex).not.toHaveBeenCalled()
    expect(chosen()).toEqual([BETA])
  })

  it('leaves Escape to the dialog', async () => {
    await ready(three())
    press('ArrowDown', search())
    press('Escape', search())
    expect(escapes).toEqual([false])
  })
})

describe('one entry per listed plugin (I49)', () => {
  it('shows name, version, author, description, license; what it can do is in the pane', async () => {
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
    show(inst)
    const row = await listedRow(ALPHA)
    for (const text of ['Alpha', '1.2.0', 'Alpha Author', 'Alpha does things.', 'MIT']) {
      expect(row).toHaveTextContent(text)
    }
    // The generic glyph, and no request for an icon the list does not name.
    expect(row.querySelector('svg')).not.toBeNull()
    expect(row.querySelector('img')).toBeNull()
    expect(inst.indexIcon).not.toHaveBeenCalled()
    const p = await selectListed(ALPHA)
    expect(p).toHaveTextContent('Read the model: every object, component, material, tag, and attribute')
    expect(p).toHaveTextContent('Ask you to pick files, and save files you choose')
    expect(p).toHaveTextContent('It can change your model.')
  })

  it('shows the list icon and revokes it on close', async () => {
    const { inst } = fake({ view: indexView({ plugins: [listedPlugin(ALPHA, 'Alpha', { iconSha256: 'a'.repeat(64) })] }) })
    inst.indexIcon.mockResolvedValue('blob:http://localhost/alpha')
    const revoke = vi.spyOn(URL, 'revokeObjectURL').mockImplementation(() => undefined)
    const { unmount } = show(inst)
    const row = await listedRow(ALPHA)
    await waitFor(() => expect(row.querySelector('img')?.getAttribute('src')).toBe('blob:http://localhost/alpha'))
    expect(inst.indexIcon).toHaveBeenCalledWith(ALPHA, true)
    unmount()
    expect(revoke).toHaveBeenCalledWith('blob:http://localhost/alpha')
  })

  it('Install: an enabled button that stages what the row shows', async () => {
    const { inst } = fake({ view: indexView({ plugins: [alpha()] }) })
    show(inst)
    const button = within(await listedRow(ALPHA)).getByRole('button', { name: 'Install' })
    expect(button).toBeEnabled()
    fireEvent.click(button)
    await waitFor(() => expect(inst.stageIndex).toHaveBeenCalledWith(ALPHA, '1.2.0'))
    expect(await screen.findByRole('dialog')).toBeInTheDocument()
  })

})

describe('the header (I49)', () => {
  it('says when the list was last checked and has Refresh, which fetches', async () => {
    const fetchedAt = Date.now() - 2 * MINUTE
    const { inst } = fake({ view: indexView({ fetchedAt, plugins: [alpha()] }) })
    show(inst)
    await listedRow(ALPHA)
    const region = await section()
    expect(region.querySelector('time')).toHaveAttribute('datetime', new Date(fetchedAt).toISOString())
    expect(within(region).queryByRole('button', { name: 'Check now' })).toBeNull()
    expect(inst.indexRefresh).not.toHaveBeenCalled()
    fireEvent.click(within(region).getByRole('button', { name: 'Refresh' }))
    await waitFor(() => expect(inst.indexRefresh).toHaveBeenCalledTimes(1))
  })

})

describe('fetching on opening (I42)', () => {
  it('fetches once when the cached list is older than ten minutes', async () => {
    const { inst } = fake({ view: indexView({ fetchedAt: OLD(), plugins: [alpha()] }) })
    show(inst)
    await waitFor(() => expect(inst.indexRefresh).toHaveBeenCalledTimes(1))
    await listedRow(ALPHA)
    expect(inst.indexRefresh).toHaveBeenCalledTimes(1)
  })

  it('does not fetch a list nine minutes old', async () => {
    const { inst } = fake({ view: indexView({ fetchedAt: Date.now() - 9 * MINUTE, plugins: [alpha()] }) })
    show(inst)
    await listedRow(ALPHA)
    expect(inst.indexRefresh).not.toHaveBeenCalled()
  })

  it('with the setting off fetches nothing until the person presses Refresh', async () => {
    setCheckSources(false)
    const { inst } = fake({ view: indexView({ fetchedAt: OLD(), plugins: [alpha()] }) })
    show(inst)
    await listedRow(ALPHA)
    expect(inst.indexRefresh).not.toHaveBeenCalled()
    fireEvent.click(within(await section()).getByRole('button', { name: 'Refresh' }))
    await waitFor(() => expect(inst.indexRefresh).toHaveBeenCalledTimes(1))
  })
})

describe('the notice strip and states (I49)', () => {
  const none = () => indexView({ state: 'none', fetchedAt: undefined })

  it('first fetch, no cache: Loading, no rows', async () => {
    const { inst } = fake({ view: none() })
    inst.indexRefresh.mockImplementation(() => new Promise<IndexView>(() => undefined))
    show(inst)
    const region = await section()
    await waitFor(() => expect(inst.indexRefresh).toHaveBeenCalledTimes(1))
    expect(region).toHaveTextContent(/Loading(\.\.\.|…)/)
    expect(region.querySelector('[data-plugin-listed]')).toBeNull()
    expect(within(region).getByRole('button', { name: 'Check now' })).toBeDisabled()
  })

  it('fetch running with a cache: the cached rows, the button disabled', async () => {
    const { inst } = fake({ view: indexView({ fetchedAt: OLD(), plugins: [alpha()] }) })
    inst.indexRefresh.mockImplementation(() => new Promise<IndexView>(() => undefined))
    show(inst)
    const row = await listedRow(ALPHA)
    await waitFor(() => expect(inst.indexRefresh).toHaveBeenCalledTimes(1))
    const region = await section()
    await waitFor(() => expect(within(region).getByRole('button', { name: 'Refresh' })).toBeDisabled())
    expect(within(row).getByRole('button', { name: 'Install' })).toBeDisabled()
    expect(region).not.toHaveTextContent(/Loading(\.\.\.|…)/)
  })

  it('ready and empty: says no plugins are listed', async () => {
    const { inst } = fake()
    show(inst)
    expect(await within(await section()).findByText('No plugins are listed yet.')).toBeInTheDocument()
  })

  it('a developer-folder copy keeps its row: says where it is from, has no button, is not under Not installed', async () => {
    // The host leaves a developer folder out of `installed` and gives its listed row the folder offer.
    const { inst } = fake({ view: indexView({ plugins: [alpha({ offer: offer('folder') })] }) })
    show(inst)
    const row = await listedRow(ALPHA)
    expect(row).toHaveTextContent('Installed from a developer folder')
    expect(within(row).queryByRole('button')).toBeNull()
    const region = await section()
    expect(region).not.toHaveTextContent('No plugins are listed yet.')
    expect(footer()).toHaveTextContent('1 listed · 1 installed')
    fireEvent.click(chip('Not installed'))
    await waitFor(() => expect(region.querySelector(`[data-plugin-listed="${ALPHA}"]`)).toBeNull())
  })

  it('stale: the line with the time, the rows, controls enabled', async () => {
    const fetchedAt = OLD()
    const f = fake({ view: indexView({ fetchedAt, plugins: [alpha()] }) })
    f.inst.indexRefresh.mockImplementation(async () => {
      f.setView(indexView({ fetchedAt, stale: true, plugins: [alpha()] }))
      throw new PluginError('network', 'Hew could not reach the server.')
    })
    show(f.inst)
    const region = await section()
    await waitFor(() => expect(region).toHaveTextContent(/Could not reach the plugin list\. Showing the list from .*\d.*\./))
    const row = await listedRow(ALPHA)
    expect(within(row).getByRole('button', { name: 'Install' })).toBeEnabled()
    expect(within(region).getByRole('button', { name: 'Refresh' })).toBeEnabled()
  })

  it('fetch failed, no cache: the reason and Retry, and file install still works', async () => {
    const f = fake({ view: none() })
    f.inst.indexRefresh.mockRejectedValueOnce(new PluginError('network', 'Hew could not reach the server.'))
    show(f.inst)
    const region = await section()
    expect(await within(region).findByText('Hew could not reach the server.')).toBeInTheDocument()
    expect(within(sidebar()).getByRole('button', { name: 'Install from a file…' })).toBeEnabled()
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
    show(inst)
    await listedRow(ALPHA)
    fireEvent.click(within(await section()).getByRole('button', { name: 'Refresh' }))
    expect(await screen.findByText('Hew could not read the plugin list.')).toBeInTheDocument()
    expect(await listedRow(ALPHA)).toBeInTheDocument()
  })

  it('setting off, no cache: Check now, and nothing is fetched before it', async () => {
    setCheckSources(false)
    const { inst } = fake({ view: none() })
    show(inst)
    const region = await section()
    const button = await within(region).findByRole('button', { name: 'Check now' })
    expect(button).toBeEnabled()
    expect(region).toHaveTextContent('Hew has not checked the plugin list yet.')
    expect(region).not.toHaveTextContent(/Loading(\.\.\.|…)/)
    expect(region.querySelector('[data-plugin-listed]')).toBeNull()
    expect(inst.indexRefresh).not.toHaveBeenCalled()
    fireEvent.click(button)
    await waitFor(() => expect(inst.indexRefresh).toHaveBeenCalledTimes(1))
  })

  it('setting off with a cache: the cached rows, controls enabled', async () => {
    setCheckSources(false)
    const { inst } = fake({ view: indexView({ fetchedAt: OLD(), plugins: [alpha()] }) })
    show(inst)
    const row = await listedRow(ALPHA)
    expect(within(row).getByRole('button', { name: 'Install' })).toBeEnabled()
    expect(within(await section()).getByRole('button', { name: 'Refresh' })).toBeEnabled()
    expect(inst.indexRefresh).not.toHaveBeenCalled()
  })

  it('setting off: icons are asked for without fetching, until a press', async () => {
    setCheckSources(false)
    const { inst } = fake({ view: indexView({ fetchedAt: OLD(), plugins: [listedPlugin(ALPHA, 'Alpha', { iconSha256: 'a'.repeat(64) })] }) })
    show(inst)
    await listedRow(ALPHA)
    await waitFor(() => expect(inst.indexIcon).toHaveBeenCalledWith(ALPHA, false))
    expect(inst.indexIcon).not.toHaveBeenCalledWith(ALPHA, true)
    fireEvent.click(within(await section()).getByRole('button', { name: 'Refresh' }))
    await waitFor(() => expect(inst.indexIcon).toHaveBeenCalledWith(ALPHA, true))
  })

  it('off: one line, no rows, nothing to fetch with, and no offers on installed plugins', async () => {
    const { inst } = fake({
      rows: [installedRow(ALPHA, 'Alpha')],
      view: indexView({ state: 'off', fetchedAt: undefined }),
    })
    show(inst)
    const region = await section()
    expect(await within(region).findByText(OFF_LINE)).toBeInTheDocument()
    expect(region.querySelector('[data-plugin-listed]')).toBeNull()
    expect(within(region).queryByRole('button', { name: /^(Refresh|Check now|Retry|Install)/ })).toBeNull()
    expect(region).not.toHaveTextContent('Last checked')
    fireEvent.click(sideRow('All'))
    const p = await selectPlugin('Alpha')
    expect(within(p).queryByRole('button', { name: /^Update to/ })).toBeNull()
    expect(inst.indexRefresh).not.toHaveBeenCalled()
  })
})

describe('installed plugins by offer, in the Installed view (I50)', () => {
  async function selected(theOffer: IndexOffer, over: Partial<Installed> = {}, extra: Parameters<typeof installedRow>[3] = {}) {
    const f = fake({
      rows: [installedRow(ALPHA, 'Alpha', over, extra)],
      view: indexView({
        plugins: [listedPlugin(ALPHA, 'Alpha', { offer: theOffer })],
        installed: [{ id: ALPHA, offer: theOffer, previousBlocked: false }],
        updates: theOffer.kind === 'update' || theOffer.kind === 'replace' ? 1 : 0,
      }),
    })
    mountSide({ installer: f.inst })
    return { ...f, p: await selectPlugin('Alpha') }
  }

  const blocked = { blocked: { reason: 'It deletes models.', version: '1.0.0' } }
  const BLOCKED_LINE = /The Hew plugin list blocked this plugin: It deletes models\./

  it('Update: an "Update to <version>" button that stages it', async () => {
    const { inst, p } = await selected(offer('update', { version: '1.2.0' }))
    fireEvent.click(await within(p).findByRole('button', { name: 'Update to 1.2.0' }))
    await waitFor(() => expect(inst.stageIndex).toHaveBeenCalledWith(ALPHA, '1.2.0'))
    expect(await screen.findByRole('dialog')).toBeInTheDocument()
  })

  it('Replace: an "Install {v}" mark on the row; the blocked line and the button in the pane', async () => {
    const { inst, p } = await selected(offer('replace', { version: '1.1.0', reason: 'It deletes models.' }), blocked)
    const button = await within(p).findByRole('button', { name: 'Install 1.1.0' })
    expect(rowById(ALPHA)!).toHaveTextContent(/Install 1\.1\.0/)
    expect(within(rowById(ALPHA)!).queryByRole('button', { name: /^Install/ })).toBeNull()
    expect(within(p).getAllByText(BLOCKED_LINE).length).toBeGreaterThan(0)
    fireEvent.click(button)
    await waitFor(() => expect(inst.stageIndex).toHaveBeenCalledWith(ALPHA, '1.1.0'))
  })

  it('Blocked: the blocked line, no install button, and the switch only turns off', async () => {
    const { inst, p: li } = await selected(offer('blocked', { reason: 'It deletes models.' }), blocked)
    expect((await within(li).findAllByText(BLOCKED_LINE)).length).toBeGreaterThan(0)
    expect(within(li).queryByRole('button', { name: /^(Update to|Install )/ })).toBeNull()
    const box = within(li).getByRole('switch', { name: 'Turn Alpha on or off' })
    expect(box).toBeEnabled()
    fireEvent.click(box)
    await waitFor(() => expect(inst.setEnabled).toHaveBeenCalledWith(ALPHA, false))
  })

  it('Blocked and off: the switch cannot turn it on', async () => {
    const { inst, p: li } = await selected(offer('blocked', { reason: 'It deletes models.' }), { ...blocked, enabled: false })
    expect((await within(li).findAllByText(BLOCKED_LINE)).length).toBeGreaterThan(0)
    const box = within(li).getByRole('switch', { name: 'Turn Alpha on or off' })
    expect(box).toBeDisabled()
    expect(inst.setEnabled).not.toHaveBeenCalled()
  })

  it('NeedsPlugin: says which version needs which plugins', async () => {
    const { p: li } = await selected(offer('needsPlugin', { version: '1.2.0', needsPlugins: [{ id: 'com.example.base', name: 'Base', range: '^1' }] }))
    await waitFor(() => expect(li).toHaveTextContent('Version 1.2.0 needs Base.'))
    expect(within(li).queryByRole('button', { name: /^Update to/ })).toBeNull()
  })

  it('Current with a newer version: says it needs a newer Hew', async () => {
    const { p: li } = await selected(offer('current', { newer: '2.0.0' }))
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
    mountSide({ installer: inst })
    const li = await selectPlugin('Alpha')
    await waitFor(() => expect(li).toHaveTextContent('No longer on the Hew plugin list.'))
    expect(await selectPlugin('Beta')).not.toHaveTextContent('No longer on the Hew plugin list.')
  })

  it('a blocked plugin’s optional permissions are locked, and say why', async () => {
    await selected(offer('blocked', { reason: 'It deletes models.' }), blocked, { optionalPermissions: ['files'] })
    await openDetails('Alpha')
    const box = await screen.findByRole('switch', { name: `Allow: ${permissionText('files')}` })
    expect(box).toBeDisabled()
    expect(document.querySelector('[data-optional-locked]')).toHaveTextContent(/plugin list/i)
  })

  it('Uninstall is unchanged on an offering plugin, its refusal included (I56)', async () => {
    const { inst, p } = await selected(offer('update', { version: '1.2.0' }))
    inst.uninstall.mockRejectedValue(new PluginError('dependency_missing', 'Other plugins still need it: com.example.top.'))
    await within(p).findByRole('button', { name: 'Update to 1.2.0' })
    fireEvent.click(within(p).getByRole('button', { name: 'Uninstall' }))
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
    show(f.inst)
    const dialog = await press()
    expect(f.inst.commit).not.toHaveBeenCalled()
    const asked = f.inst.indexView.mock.calls.length
    fireEvent.click(within(dialog).getByRole('button', { name: 'Install' }))
    await waitFor(() => expect(f.inst.commit).toHaveBeenCalledWith('tok', true))
    await waitFor(() => expect(screen.queryByRole('dialog')).toBeNull())
    expect(f.inst.setEnabled).not.toHaveBeenCalled()
    // What was written changes: the store says so, and the view is read again.
    f.change({
      rows: [installedRow(ALPHA, 'Alpha')],
      view: indexView({ plugins: [alpha({ offer: offer('current') })], installed: [{ id: ALPHA, offer: offer('current'), previousBlocked: false }] }),
    })
    await waitFor(() => expect(f.inst.indexView.mock.calls.length).toBeGreaterThan(asked))
    await waitFor(async () => expect(within(await listedRow(ALPHA)).getByText('Installed')).toBeInTheDocument())
    expect(within(await listedRow(ALPHA)).queryByRole('button', { name: 'Install' })).toBeNull()
  })

  it('Cancel drops the pending install', async () => {
    const { inst } = fake({ view: view() })
    show(inst)
    fireEvent.click(within(await press()).getByRole('button', { name: 'Cancel' }))
    await waitFor(() => expect(inst.commit).toHaveBeenCalledWith('tok', false))
    expect(screen.queryByRole('dialog')).toBeNull()
  })

  it('on the desktop a no in the native confirmation installs nothing', async () => {
    const { inst } = fake({ view: view(), tier: 'desktop' })
    inst.commit.mockResolvedValue(null)
    show(inst)
    fireEvent.click(within(await press()).getByRole('button', { name: 'Install' }))
    expect(await screen.findByText('Nothing was installed.')).toBeInTheDocument()
  })

  it('shows a refused download as its text and no sheet', async () => {
    const { inst } = fake({ view: view() })
    inst.stageIndex.mockRejectedValue(new PluginError('install_hash_mismatch', 'The download did not match the plugin list. Try again later.'))
    show(inst)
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
    show(f.inst)
    fireEvent.click(within(await listedRow(ALPHA)).getByRole('button', { name: 'Install' }))
    expect(await screen.findByText('This version is no longer available.')).toBeInTheDocument()
    await waitFor(async () => expect((await section()).querySelector(`[data-plugin-listed="${ALPHA}"]`)).toBeNull())
  })
})

describe('busy (I49)', () => {
  const view = () =>
    indexView({
      plugins: [
        alpha(),
        listedPlugin(BETA, 'Beta'),
        listedPlugin('com.example.old', 'Old', { offer: offer('update', { version: '2.0.0' }) }),
        listedPlugin('com.example.bad', 'Bad', { offer: offer('replace', { version: '3.0.0', reason: 'No.' }) }),
      ],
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
    expect(within(await selectListed('com.example.old')).getByRole('button', { name: 'Update to 2.0.0' })).toBeDisabled()
    expect(within(await selectListed('com.example.bad')).getByRole('button', { name: 'Install 3.0.0' })).toBeDisabled()
    fireEvent.click(sideRow('All'))
    expect(within(await selectPlugin('Old')).getByRole('button', { name: 'Update to 2.0.0' })).toBeDisabled()
  }

  it('disables every Install, Update, Replace and Refresh while a stage runs', async () => {
    const { inst } = fake({ rows: rows(), view: view() })
    inst.stageIndex.mockImplementation(() => new Promise<PendingView>(() => undefined))
    show(inst)
    fireEvent.click(within(await listedRow(ALPHA)).getByRole('button', { name: 'Install' }))
    await expectAllDisabled()
  })

  it('and while the commit runs', async () => {
    const { inst } = fake({ rows: rows(), view: view() })
    inst.commit.mockImplementation(() => new Promise<Installed | null>(() => undefined))
    show(inst)
    fireEvent.click(within(await listedRow(ALPHA)).getByRole('button', { name: 'Install' }))
    fireEvent.click(within(await screen.findByRole('dialog')).getByRole('button', { name: 'Install' }))
    await waitFor(() => expect(inst.commit).toHaveBeenCalled())
    await expectAllDisabled()
  })
})

describe('the update count the side writes (I53)', () => {
  const updating = () => indexView({ installed: [{ id: ALPHA, offer: offer('update', { version: '1.2.0' }), previousBlocked: false }], updates: 1 })

  it('writes the count, and again after the store changes', async () => {
    const f = fake({ rows: [installedRow(ALPHA, 'Alpha')], view: updating() })
    mountSide({ installer: f.inst })
    await waitFor(() => expect(localStorage.getItem('hew.plugin.updates')).toBe('1'))
    f.change({ view: indexView() })
    await waitFor(() => expect(localStorage.getItem('hew.plugin.updates')).toBe('0'))
  })

  it('writes zero while the list is off', async () => {
    localStorage.setItem('hew.plugin.updates', '2')
    const { inst } = fake({ view: indexView({ state: 'off' }) })
    mountSide({ installer: inst })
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

  it('the detail pane and the Details page say the same', async () => {
    const { inst } = fake({ rows: [installedRow(ALPHA, 'Alpha')] })
    mountSide({ installer: inst })
    const p = await selectPlugin('Alpha')
    expect(p).toHaveTextContent(LISTED)
    fireEvent.click(within(p).getByRole('button', { name: 'Details of Alpha' }))
    await screen.findByRole('tab', { name: 'Overview' })
    expect(document.body).toHaveTextContent(LISTED)
    expect(document.body).not.toHaveTextContent('From index')
  })
})

// What a press does after `install_not_on_list` (I31): one fetch of the list,
// then one retry or a disabled button. Both screens share `stageListed`.
// An entry that cannot be installed says why, with no enabled Install; the
// pane's Install is there and disabled.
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
    show(f.inst)
    return f
  }

  const installButton = async () => within(await listedRow(ALPHA)).getByRole('button', { name: 'Install' })
  const refreshButton = async () => within(await section()).getByRole('button', { name: 'Refresh' })

  /** The press is over: the fetch was made and nothing is running. */
  async function settled(f: ReturnType<typeof fake>, fetches = 1) {
    await waitFor(() => expect(f.inst.indexRefresh).toHaveBeenCalledTimes(fetches))
    await waitFor(async () => expect(await refreshButton()).toBeEnabled())
  }

  const paneInstall = async () => within(await selectListed(ALPHA)).getByRole('button', { name: 'Install' })

  async function expectRowGone() {
    await waitFor(async () => {
      const row = await listedRow(ALPHA)
      expect(row).toHaveTextContent(GONE)
      expectNoWayToInstall(row)
    })
    const p = await selectListed(ALPHA)
    expect(p).toHaveTextContent(GONE)
    expect(within(p).getByRole('button', { name: 'Install' })).toBeDisabled()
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

  /** The installed plugin's detail pane, in the Installed view. */
  const card = async () => {
    fireEvent.click(sideRow('All'))
    return selectPlugin('Alpha')
  }

  it.each(['update', 'replace'] as const)('a changed offer on an installed plugin (%s) is staged once more', async (kind) => {
    const f = mount({ rows: [installedRow(ALPHA, 'Alpha')], view: cardAt(kind, '1.2.0') })
    f.inst.stageIndex.mockRejectedValueOnce(notOnList())
    f.inst.indexRefresh.mockImplementation(async () => f.setView(cardAt(kind, '1.3.0')))
    fireEvent.click(await within(await card()).findByRole('button', { name: CARD_LABEL[kind]('1.2.0') }))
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

  it.each(['update', 'replace'] as const)('an unchanged offer disables the installed plugin’s button (%s)', async (kind) => {
    const f = mount({ rows: [installedRow(ALPHA, 'Alpha')], view: cardAt(kind, '1.2.0') })
    f.inst.stageIndex.mockRejectedValue(notOnList())
    const name = CARD_LABEL[kind]('1.2.0')
    const p = await card()
    fireEvent.click(await within(p).findByRole('button', { name }))
    await waitFor(() => expect(f.inst.indexRefresh).toHaveBeenCalledTimes(1))
    await waitFor(() => {
      expect(p).toHaveTextContent(GONE)
      expect(within(p).getByRole('button', { name })).toBeDisabled()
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
    expectNoWayToInstall(await listedRow(ALPHA))
    expect(await listedRow(ALPHA)).not.toHaveTextContent(GONE)
    expect(await paneInstall()).toBeDisabled()
    expect(f.inst.stageIndex).toHaveBeenCalledTimes(1)
  })
})
