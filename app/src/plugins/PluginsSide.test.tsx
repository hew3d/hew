// The Plugins side of the Library window (LIBRARY-PLUGINS-SIDE.md D15 to D18,
// D22 to D30): its sidebar, the Installed view, the detail pane, the Details
// page, keys, and what it reports to the dialog. The plugin list view itself
// is a later package: only its sidebar row and its area are asked for here.

import { act, cleanup, fireEvent, screen, waitFor, within } from '@testing-library/react'
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest'
import { requiresPreview } from '../test/requiresPreview'
import { indexView, installedRow, listedPlugin, offer } from './indexViewKit'
import type { HostEntry, PaneData } from './paneData'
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
  querySideRow,
  releaseKeys,
  rowById,
  rowIds,
  rowOf,
  search,
  selectPlugin,
  sidebar,
  sideRow,
  type,
} from './pluginsSideKit'
import type { ConsentPayload, IndexView, Installed, Listed, PendingView, PluginInstaller } from './types'

beforeEach((ctx) => requiresPreview(ctx, 'plugins'))
beforeEach(() => localStorage.clear())
afterEach(() => {
  cleanup()
  releaseKeys()
  vi.restoreAllMocks()
  localStorage.clear()
})

const ONE = 'com.example.one'
const TWO = 'com.example.two'
const THREE = 'com.example.three'
const BAD = 'com.example.bad'

type Row = Extract<Listed, { kind: 'installed' }>

function row(id: string, name: string, over: Partial<Installed> = {}, extra: Partial<Row> & { description?: string } = {}): Listed {
  const { description, ...rest } = extra
  const made = installedRow(id, name, { source: { kind: 'file', name: 'x.hewplugin' }, ...over }) as Row
  return { ...made, manifest: { ...made.manifest, ...(description === undefined ? {} : { description }) }, ...rest }
}

const consent: ConsentPayload = {
  id: ONE,
  name: 'One',
  version: '1.0.0',
  permissions: [],
  optional: [],
  warnings: [],
  on_startup: false,
  activation_reason: null,
  signer: null,
  unsigned: true,
  source: { kind: 'file', name: 'one.hewplugin' },
  replaces: null,
  update: null,
}

function fake(rows: Listed[], options: { tier?: 'desktop' | 'web'; view?: IndexView; devMode?: boolean } = {}) {
  let current = rows
  const listeners = new Set<() => void>()
  const inst = {
    tier: options.tier ?? 'web',
    list: vi.fn(async () => current),
    pickAndStage: vi.fn(async (): Promise<PendingView | null> => ({ token: 'tok', consent })),
    stageFile: vi.fn(async (): Promise<PendingView> => ({ token: 'tok', consent })),
    commit: vi.fn(async (_t: string, _accept: boolean): Promise<Installed | null> => null),
    setEnabled: vi.fn(async (_id: string, _on: boolean): Promise<string[]> => []),
    uninstall: vi.fn(async (_id: string) => undefined),
    rollback: vi.fn(async (_id: string) => undefined),
    iconUrl: vi.fn(async () => null),
    onChanged: (fn: () => void) => {
      listeners.add(fn)
      return () => void listeners.delete(fn)
    },
    ...(options.devMode === undefined ? {} : { devMode: vi.fn(async () => options.devMode === true) }),
    ...(options.view === undefined
      ? {}
      : {
          indexView: vi.fn(async () => options.view!),
          indexRefresh: vi.fn(async () => options.view!),
          indexIcon: vi.fn(async () => null),
          stageIndex: vi.fn(async (): Promise<PendingView> => ({ token: 'tok', consent })),
        }),
  }
  return {
    inst: inst as unknown as PluginInstaller & typeof inst & {
      indexView: ReturnType<typeof vi.fn>
      indexRefresh: ReturnType<typeof vi.fn>
      stageIndex: ReturnType<typeof vi.fn>
    },
    set: (next: Listed[]) => {
      current = next
      act(() => listeners.forEach((l) => l()))
    },
  }
}

const updateFor = (id: string, version = '2.0.0') => ({ id, previousBlocked: false, offer: offer('update', { version }) })

/** Three plugins and an unreadable one: One has an update and is on the list,
 *  Two is off, Three has stopped. */
function mixed(tier: 'desktop' | 'web' = 'web') {
  return fake(
    [
      row(ONE, 'Cut List', {}, { description: 'Lists every board.', running_in: 1, stopped_in: 0, blocked_in: 0 }),
      row(TWO, 'Stair Maker', { enabled: false }, { description: 'Builds stairs.' }),
      row(THREE, 'Gear Wheel', {}, { running_in: 0, stopped_in: 1, blocked_in: 0, last_stop: { reason: 'error', at: 1 } }),
      { kind: 'unreadable', id: BAD, reason: 'record format 2' },
    ],
    {
      tier,
      view: indexView({
        plugins: [
          listedPlugin(ONE, 'Cut List', { author: { name: 'Ana Ruiz' }, license: 'Apache-2.0' }),
          listedPlugin('com.example.other', 'Other'),
        ],
        installed: [updateFor(ONE)],
        updates: 1,
      }),
    },
  )
}

async function shown(f: ReturnType<typeof fake>, data?: PaneData) {
  const r = mountSide({ installer: f.inst, data })
  await waitFor(() => expect(rowIds().length).toBeGreaterThan(0))
  return r
}

const chip = (name: string) => within(within(center()).getByRole('group', { name: 'Show' })).getByRole('button', { name })
const viewButton = (name: 'Grid view' | 'List view') => within(within(center()).getByRole('group', { name: 'View' })).getByRole('button', { name })
const heading = (name: string) => within(center()).getByRole('heading', { name })
const form = () => center().querySelector('[data-plugin-form]')?.getAttribute('data-plugin-form')
const selected = () => rowIds().filter((id) => rowById(id)!.getAttribute('aria-selected') === 'true')

describe('the sidebar', () => {
  it('lists the Installed rows and Get plugins, with counts', async () => {
    await shown(mixed())
    const bar = sidebar()
    expect(within(bar).getByText('Installed')).toBeInTheDocument()
    expect(within(bar).getByText('Get plugins')).toBeInTheDocument()
    await waitFor(() => expect(sideRow('Updates')).toHaveTextContent(/Updates\s*1/))
    expect(sideRow('All')).toHaveTextContent(/All\s*4/)
    await waitFor(() => expect(sideRow('Needs attention')).toHaveTextContent(/Needs attention\s*2/))
    expect(sideRow('Hew plugin list')).toHaveTextContent(/Hew plugin list\s*2/)
    expect(within(bar).getByRole('button', { name: 'Install from a file…' })).toBeInTheDocument()
    expect(sideRow('All')).toHaveAttribute('aria-current')
    expect(sideRow('Updates')).not.toHaveAttribute('aria-current')
  })

  it('counts Updates and Needs attention in the warning color only above zero', async () => {
    const f = mixed()
    await shown(f)
    await waitFor(() => expect(sideRow('Updates').querySelector('[data-tone="warning"]')).not.toBeNull())
    expect(sideRow('Needs attention').querySelector('[data-tone="warning"]')).not.toBeNull()
    expect(sideRow('All').querySelector('[data-tone="warning"]')).toBeNull()
    cleanup()
    await shown(fake([row(ONE, 'One')]))
    expect(sideRow('Updates')).toHaveTextContent(/Updates\s*0/)
    expect(sideRow('Updates').querySelector('[data-tone="warning"]')).toBeNull()
    expect(sideRow('Needs attention').querySelector('[data-tone="warning"]')).toBeNull()
  })

  it('has Developer folders only with developer mode on or such a plugin', async () => {
    await shown(fake([row(ONE, 'One')], { tier: 'desktop', devMode: false }))
    expect(querySideRow('Developer folders')).toBeNull()
    cleanup()
    await shown(fake([row(ONE, 'One')], { tier: 'desktop', devMode: true }))
    await waitFor(() => expect(sideRow('Developer folders')).toHaveTextContent(/Developer folders\s*0/))
    cleanup()
    await shown(fake([row(ONE, 'One'), row(TWO, 'Two', { source: { kind: 'file', name: 'mine', origin: 'folder' } })]))
    expect(sideRow('Developer folders')).toHaveTextContent(/Developer folders\s*1/)
  })

  it('marks the plugin list row when it is stale, and says nothing when the list is off', async () => {
    const stale = indexView({ stale: true, plugins: [listedPlugin('com.example.other', 'Other')] })
    const f = fake([row(ONE, 'One')], { view: stale })
    f.inst.indexRefresh.mockRejectedValue(new PluginError('index_unreachable', 'Could not reach it.'))
    await shown(f)
    await waitFor(() => expect(sideRow('Hew plugin list').querySelector('[data-tone="warning"]')).not.toBeNull())
    expect(sideRow('Hew plugin list').textContent).not.toMatch(/\d/)
    cleanup()
    await shown(fake([row(ONE, 'One')], { view: indexView({ state: 'off', fetchedAt: undefined }) }))
    expect(sideRow('Hew plugin list').textContent?.trim()).toBe('Hew plugin list')
    expect(sideRow('Hew plugin list').querySelector('[data-tone="warning"]')).toBeNull()
  })

  it('opens the plugin list\'s area, and a row brings the Installed view back', async () => {
    await shown(mixed())
    expect(within(center()).queryByRole('region', { name: 'Get plugins' })).toBeNull()
    fireEvent.click(sideRow('Hew plugin list'))
    expect(sideRow('Hew plugin list')).toHaveAttribute('aria-current')
    expect(within(center()).getByRole('region', { name: 'Get plugins' })).toBeInTheDocument()
    expect(heading('Hew plugin list')).toBeInTheDocument()
    expect(rowIds()).toEqual([])
    fireEvent.click(sideRow('All'))
    expect(heading('Installed plugins')).toBeInTheDocument()
    expect(rowIds()).toHaveLength(4)
  })
})

describe('the Installed view', () => {
  it('each sidebar row shows its plugins under its name', async () => {
    await shown(mixed())
    expect(heading('Installed plugins')).toBeInTheDocument()
    expect(rowIds()).toEqual([ONE, TWO, THREE, BAD])
    fireEvent.click(sideRow('Updates'))
    expect(heading('Updates')).toBeInTheDocument()
    await waitFor(() => expect(rowIds()).toEqual([ONE]))
    fireEvent.click(sideRow('Needs attention'))
    expect(heading('Needs attention')).toBeInTheDocument()
    expect(rowIds()).toEqual([THREE, BAD])
  })

  it('shows developer folders under their row', async () => {
    await shown(fake([row(ONE, 'One'), row(TWO, 'Two', { source: { kind: 'dir', path: '/home/me/two' } })], { tier: 'desktop', devMode: true }))
    fireEvent.click(sideRow('Developer folders'))
    expect(heading('Developer folders')).toBeInTheDocument()
    expect(rowIds()).toEqual([TWO])
  })

  it('a folder still being checked is not in Needs attention, and its status is not a warning', async () => {
    const dir = { kind: 'dir', path: '/home/me/two' } as const
    await shown(
      fake(
        [
          row(ONE, 'One', { source: dir }, { dev_problem: 'folder_not_checked' }),
          row(TWO, 'Two', { source: dir }, { dev_problem: 'folder_missing' }),
        ],
        { tier: 'desktop', devMode: true },
      ),
    )
    await waitFor(() => expect(sideRow('Needs attention')).toHaveTextContent(/Needs attention\s*1/))
    expect(rowById(ONE)!.querySelector('[data-tone="warning"]')).toBeNull()
    expect(rowById(TWO)!.querySelector('[data-plugin-folder-state][data-tone="warning"]')).not.toBeNull()
    fireEvent.click(sideRow('Needs attention'))
    expect(rowIds()).toEqual([TWO])
  })

  it('a plugin the web host reports stopped joins Needs attention', async () => {
    let states: Record<string, HostEntry> = {}
    const listeners = new Set<() => void>()
    const data: PaneData = {
      tier: 'web',
      hostStates: () => states,
      onState: (fn) => {
        listeners.add(fn)
        return () => void listeners.delete(fn)
      },
      console: async () => [],
      onConsole: () => () => {},
      activity: async () => [],
      onActivity: () => () => {},
    }
    await shown(fake([row(ONE, 'One')]), data)
    expect(sideRow('Needs attention')).toHaveTextContent(/Needs attention\s*0/)
    states = { [ONE]: { state: 'crashed', reason: 'error', at: 1 } }
    act(() => listeners.forEach((l) => l()))
    await waitFor(() => expect(sideRow('Needs attention')).toHaveTextContent(/Needs attention\s*1/))
    const run = rowById(ONE)!.querySelector('[data-plugin-run]')!
    expect(run).toHaveTextContent('Stopped: it ran into an error.')
    expect(run).toHaveAttribute('data-tone', 'warning')
  })

  it('the All, On and Off chips combine with the sidebar row', async () => {
    await shown(mixed())
    expect(chip('All')).toHaveAttribute('aria-pressed', 'true')
    fireEvent.click(chip('On'))
    expect(chip('On')).toHaveAttribute('aria-pressed', 'true')
    expect(rowIds()).toEqual([ONE, THREE])
    fireEvent.click(chip('Off'))
    expect(rowIds()).toEqual([TWO])
    fireEvent.click(sideRow('Needs attention'))
    fireEvent.click(chip('On'))
    expect(rowIds()).toEqual([THREE])
    fireEvent.click(chip('All'))
    expect(rowIds()).toEqual([THREE, BAD])
    // The counts are of the plugins, not of what the chips leave.
    expect(sideRow('All')).toHaveTextContent(/All\s*4/)
  })

  it('searches name, description and, where the list knows it, author', async () => {
    await shown(mixed())
    for (const [text, expected] of [
      ['stair m', [TWO]],
      ['EVERY BOARD', [ONE]],
      ['ruiz', [ONE]],
      ['', [ONE, TWO, THREE, BAD]],
    ] as const) {
      type(text)
      await waitFor(() => expect(rowIds()).toEqual(expected))
    }
  })

  it('a row shows the version, where it came from, its status, its switch and its update', async () => {
    await shown(mixed())
    const one = rowById(ONE)!
    expect(within(one).getByText('1.0.0')).toBeInTheDocument()
    expect(within(one).getByText('From file')).toBeInTheDocument()
    expect(within(one).getByText('Running')).toBeInTheDocument()
    expect(within(one).getByRole('switch', { name: 'Turn Cut List on or off' })).toBeChecked()
    await waitFor(() => expect(one).toHaveTextContent(/Update 2\.0\.0/))
    // A mark, not a button.
    expect(within(one).queryByRole('button', { name: /Update/ })).toBeNull()
    expect(rowById(TWO)!).not.toHaveTextContent(/Update/)
  })

  it('shows a list install as from the Hew plugin list', async () => {
    await shown(fake([installedRow(ONE, 'One', { source: { kind: 'index', id: ONE, url: 'github:acme/tools' } })]))
    expect(rowById(ONE)!).toHaveTextContent(/plugin list/)
  })
})

describe('list and grid', () => {
  it('starts as a list, and remembers the choice for Installed alone', async () => {
    localStorage.setItem('hew.library.view', 'grid')
    await shown(mixed())
    expect(form()).toBe('list')
    expect(viewButton('List view')).toHaveAttribute('aria-pressed', 'true')
    fireEvent.click(viewButton('Grid view'))
    expect(form()).toBe('grid')
    expect(viewButton('Grid view')).toHaveAttribute('aria-pressed', 'true')
    expect(localStorage.getItem('hew.plugins.view.installed')).toBe('grid')
    expect(localStorage.getItem('hew.plugins.view.list')).toBeNull()
    expect(localStorage.getItem('hew.library.view')).toBe('grid')
    // The four Installed rows share it.
    fireEvent.click(sideRow('Needs attention'))
    expect(form()).toBe('grid')
    cleanup()
    await shown(mixed())
    expect(form()).toBe('grid')
    fireEvent.click(viewButton('List view'))
    expect(localStorage.getItem('hew.plugins.view.installed')).toBe('list')
    expect(localStorage.getItem('hew.library.view')).toBe('grid')
  })

  it('a grid tile carries the same facts and the same hook', async () => {
    localStorage.setItem('hew.plugins.view.installed', 'grid')
    const f = mixed()
    await shown(f)
    const one = rowById(ONE)!
    expect(within(one).getByText('Cut List')).toBeInTheDocument()
    expect(within(one).getByText('From file')).toBeInTheDocument()
    expect(within(one).getByText('Running')).toBeInTheDocument()
    await waitFor(() => expect(one).toHaveTextContent(/Update 2\.0\.0/))
    fireEvent.click(within(one).getByRole('switch', { name: 'Turn Cut List on or off' }))
    await waitFor(() => expect(f.inst.setEnabled).toHaveBeenCalledWith(ONE, false))
    expect(within(rowById(BAD)!).queryByRole('switch')).toBeNull()
  })
})

describe('the empty states', () => {
  const INTRO = 'Plugins are add-ons made by other people. A plugin that is turned on runs in a sandbox, and can do only what you allowed when you installed it.'

  it('says Loading… until the list answers', async () => {
    const f = fake([])
    f.inst.list.mockImplementation(() => new Promise<Listed[]>(() => undefined))
    mountSide({ installer: f.inst })
    expect(within(center()).getByText('Loading…')).toBeInTheDocument()
    expect(screen.queryByText('No plugins are installed.')).toBeNull()
  })

  it('with nothing installed: the line, the introduction and two ways on', async () => {
    mountSide({ installer: fake([]).inst })
    expect(await within(center()).findByText('No plugins are installed.')).toBeInTheDocument()
    expect(within(center()).getByText((_, el) => el?.textContent?.replace(/\s+/g, ' ').trim() === INTRO)).toBeInTheDocument()
    expect(within(center()).getByRole('button', { name: 'Install from a file…' })).toBeInTheDocument()
    fireEvent.click(within(center()).getByRole('button', { name: 'Browse the Hew plugin list' }))
    expect(within(center()).getByRole('region', { name: 'Get plugins' })).toBeInTheDocument()
    expect(sideRow('Hew plugin list')).toHaveAttribute('aria-current')
  })

  it('shows the list\'s status line and Retry beneath when its check failed', async () => {
    const f = fake([], { view: indexView({ state: 'none', fetchedAt: undefined }) })
    f.inst.indexRefresh.mockRejectedValue(new PluginError('index_unreachable', 'Hew could not reach the plugin list.'))
    mountSide({ installer: f.inst })
    expect(await within(center()).findByText('Hew could not reach the plugin list.')).toBeInTheDocument()
    expect(within(center()).getByText('No plugins are installed.')).toBeInTheDocument()
    fireEvent.click(within(center()).getByRole('button', { name: 'Retry' }))
    await waitFor(() => expect(f.inst.indexRefresh).toHaveBeenCalledTimes(2))
  })

  it('says one line for an empty view, and names the search that matched nothing', async () => {
    await shown(fake([row(ONE, 'One')]))
    fireEvent.click(sideRow('Updates'))
    expect(within(center()).getByText('No plugins here.')).toBeInTheDocument()
    expect(screen.queryByText('No plugins are installed.')).toBeNull()
    fireEvent.click(sideRow('All'))
    fireEvent.click(chip('Off'))
    expect(within(center()).getByText('No plugins here.')).toBeInTheDocument()
    fireEvent.click(chip('All'))
    type('zebra')
    expect(within(center()).getByText('No plugins match “zebra”.')).toBeInTheDocument()
    expect(screen.queryByText('No plugins here.')).toBeNull()
  })
})

describe('the footer', () => {
  it('counts the plugins, those on and the updates, with the keys', async () => {
    await shown(mixed())
    await waitFor(() => expect(footer()).toHaveTextContent(/4 plugins · 2 on · 1 updates?/))
    expect(footer()).toHaveTextContent(/↵\s*Details\s*·\s*Esc\s*Close/)
  })

  it('on a Details page offers only "Esc Back", keeps the counts, and restores the view\'s line on leaving', async () => {
    await shown(mixed())
    await waitFor(() => expect(footer()).toHaveTextContent(/4 plugins · 2 on · 1 updates?/))
    const hints = (): string => (footer().querySelector('.hwlib__hints')?.textContent ?? '').replace(/\s+/g, ' ').trim()
    const counts = (): string => footer().querySelector('.hwlib__footer-path')?.textContent ?? ''
    const before = counts()
    press('ArrowDown', search())
    press('Enter', search())
    expect(screen.getByRole('region', { name: 'Details of Cut List' })).toBeInTheDocument()
    expect(hints()).toBe('Esc Back')
    expect(counts()).toBe(before)
    press('Escape')
    expect(screen.queryByRole('region', { name: /^Details of / })).toBeNull()
    expect(hints()).toBe('↵ Details · Esc Close')
  })
})

describe('selection and the detail pane', () => {
  it('selects nothing when a view opens, and says so', async () => {
    await shown(mixed())
    expect(selected()).toEqual([])
    expect(within(pane()).getByText('Select a plugin to see what it can do.')).toBeInTheDocument()
    fireEvent.click(rowById(TWO)!)
    expect(selected()).toEqual([TWO])
    expect(screen.queryByText('Select a plugin to see what it can do.')).toBeNull()
    fireEvent.click(rowById(ONE)!)
    expect(selected()).toEqual([ONE])
    fireEvent.click(sideRow('Updates'))
    expect(selected()).toEqual([])
    expect(within(pane()).getByText('Select a plugin to see what it can do.')).toBeInTheDocument()
  })

  it('shows an installed plugin: by-line, description, status, update, permissions, source, Details and Uninstall', async () => {
    const made = row(ONE, 'Cut List', {}, { description: 'Lists every board.', running_in: 1, stopped_in: 0, blocked_in: 0, previous_version: '0.9.0' }) as Row
    made.manifest = { ...made.manifest, optionalPermissions: ['files'] }
    const f = fake([made], {
      view: indexView({
        plugins: [listedPlugin(ONE, 'Cut List', { author: { name: 'Ana Ruiz' }, license: 'Apache-2.0' })],
        installed: [updateFor(ONE)],
        updates: 1,
      }),
    })
    await shown(f)
    const p = await selectPlugin('Cut List')
    await waitFor(() => expect(p).toHaveTextContent('1.0.0 · By Ana Ruiz · Apache-2.0'))
    expect(within(p).getByText('Lists every board.')).toBeInTheDocument()
    expect(within(p).getByText('Running')).toBeInTheDocument()
    expect(p).toHaveTextContent('Version 2.0.0 is on the Hew plugin list.')
    expect(within(p).getByText('What it can do')).toBeInTheDocument()
    expect(within(p).getByText('Read the model: every object, component, material, tag, and attribute')).toBeInTheDocument()
    expect(within(p).getByText('May ask for later:')).toBeInTheDocument()
    expect(within(p).getByText('From file')).toBeInTheDocument()
    expect(within(p).getByRole('button', { name: 'Details of Cut List' })).toHaveTextContent('Details')
    expect(p.querySelector(`[data-plugin-details="${ONE}"]`)).not.toBeNull()
    expect(within(p).getByRole('button', { name: 'Uninstall' })).toBeInTheDocument()
    expect(within(p).queryByRole('button', { name: /Roll back/ })).toBeNull()
    fireEvent.click(within(p).getByRole('button', { name: 'Update to 2.0.0' }))
    await waitFor(() => expect(f.inst.stageIndex).toHaveBeenCalledWith(ONE, '2.0.0'))
    expect(await screen.findByRole('dialog')).toBeInTheDocument()
  })

  it('shows no author or license for a plugin the list does not have', async () => {
    await shown(mixed())
    const p = await selectPlugin('Stair Maker')
    expect(p).toHaveTextContent('1.0.0')
    expect(p).not.toHaveTextContent(/By |Apache|MIT/)
  })

  it('offers "Install {v}" for a replacement, and keeps a blocked plugin from turning on', async () => {
    const f = fake([row(ONE, 'One', { enabled: false, blocked: { reason: 'It deletes files.' } })], {
      view: indexView({ installed: [{ id: ONE, previousBlocked: false, offer: offer('replace', { version: '1.1.0', reason: 'It deletes files.' }) }], updates: 1 }),
    })
    await shown(f)
    const p = await selectPlugin('One')
    expect(await within(p).findByRole('button', { name: 'Install 1.1.0' })).toBeEnabled()
    expect(p).toHaveTextContent('It deletes files.')
    expect(within(rowById(ONE)!).getByRole('switch', { name: 'Turn One on or off' })).toBeDisabled()
  })

  it('offers no update button for a plugin without one', async () => {
    await shown(mixed())
    const p = await selectPlugin('Stair Maker')
    expect(within(p).queryByRole('button', { name: /^(Update|Install)/ })).toBeNull()
  })
})

describe('the Details page', () => {
  const withPrevious = () =>
    fake([row(ONE, 'Cut List', { version: '2.0.0' }, { previous_version: '1.0.0' }), row(TWO, 'Two')], {
      view: indexView({ installed: [updateFor(ONE, '3.0.0')], updates: 1 }),
    })

  it('carries the back link, the switch, Update, Roll back and Uninstall; the sidebar stays', async () => {
    await shown(withPrevious())
    await openDetails('Cut List')
    const c = center()
    expect(within(c).getByRole('button', { name: /^‹\s*Installed plugins$/ })).toBeInTheDocument()
    expect(within(c).getByRole('switch', { name: 'Turn Cut List on or off' })).toBeChecked()
    expect(within(c).getByRole('button', { name: 'Update to 3.0.0' })).toBeInTheDocument()
    expect(within(c).getByRole('button', { name: 'Roll back to 1.0.0' })).toBeInTheDocument()
    expect(within(c).getByRole('button', { name: 'Uninstall' })).toBeInTheDocument()
    expect(within(c).getAllByRole('tab').map((t) => t.textContent)).toEqual(['Overview', 'Console', 'Activity'])
    expect(screen.queryByRole('complementary', { name: 'Selected plugin' })).toBeNull()
    expect(rowIds()).toEqual([])
    expect(sideRow('All')).toBeInTheDocument()
  })

  it('says so when the version before is blocked, and does not roll back to it', async () => {
    const f = fake([row(ONE, 'One', { version: '2.0.0' }, { previous_version: '1.0.0' })], {
      view: indexView({ installed: [{ id: ONE, previousBlocked: true, offer: offer('current') }] }),
    })
    await shown(f)
    await openDetails('One')
    await waitFor(() => expect(screen.getByRole('button', { name: 'Roll back to 1.0.0' })).toBeDisabled())
    expect(center()).toHaveTextContent('The Hew plugin list blocked version 1.0.0.')
  })

  it('the back link returns to the view it came from', async () => {
    await shown(withPrevious())
    fireEvent.click(sideRow('Updates'))
    await waitFor(() => expect(rowIds()).toEqual([ONE]))
    await openDetails('Cut List')
    fireEvent.click(within(center()).getByRole('button', { name: /^‹\s*Updates$/ }))
    expect(screen.queryByRole('region', { name: 'Details of Cut List' })).toBeNull()
    expect(heading('Updates')).toBeInTheDocument()
    expect(rowIds()).toEqual([ONE])
  })

  it('choosing a sidebar row leaves it', async () => {
    await shown(withPrevious())
    await openDetails('Cut List')
    fireEvent.click(sideRow('All'))
    expect(screen.queryByRole('region', { name: 'Details of Cut List' })).toBeNull()
    expect(rowIds()).toEqual([ONE, TWO])
  })

  it('a question open over it takes Escape first', async () => {
    const f = withPrevious()
    await shown(f)
    await openDetails('Cut List')
    fireEvent.click(screen.getByRole('button', { name: 'Uninstall' }))
    expect(screen.getByRole('group', { name: 'Uninstall Cut List?' })).toBeInTheDocument()
    press('Escape')
    expect(screen.queryByRole('group', { name: 'Uninstall Cut List?' })).toBeNull()
    expect(screen.getByRole('region', { name: 'Details of Cut List' })).toBeInTheDocument()
    expect(f.inst.uninstall).not.toHaveBeenCalled()
  })
})

describe('keys', () => {
  it('Down selects the first row from the search box, then Down and Up move and stop at the ends', async () => {
    await shown(mixed())
    search().focus()
    press('ArrowDown')
    expect(selected()).toEqual([ONE])
    press('ArrowDown')
    expect(selected()).toEqual([TWO])
    press('ArrowUp')
    press('ArrowUp')
    expect(selected()).toEqual([ONE])
    for (let i = 0; i < 6; i++) press('ArrowDown')
    expect(selected()).toEqual([BAD])
  })

  it('moves through what the search leaves', async () => {
    await shown(mixed())
    type('gear')
    press('ArrowDown', search())
    expect(selected()).toEqual([THREE])
  })

  it('Left and Right move through tiles', async () => {
    localStorage.setItem('hew.plugins.view.installed', 'grid')
    await shown(mixed())
    press('ArrowDown', document.body)
    press('ArrowRight', document.body)
    expect(selected()).toEqual([TWO])
    press('ArrowLeft', document.body)
    expect(selected()).toEqual([ONE])
  })

  it('Enter with nothing selected does nothing', async () => {
    await shown(mixed())
    press('Enter', search())
    expect(screen.queryByRole('region', { name: /^Details of / })).toBeNull()
    expect(selected()).toEqual([])
  })

  it('Enter opens Details of the selected plugin, and Escape returns to the view', async () => {
    await shown(mixed())
    press('ArrowDown', search())
    press('Enter', search())
    expect(screen.getByRole('region', { name: 'Details of Cut List' })).toBeInTheDocument()
    press('Escape')
    expect(screen.queryByRole('region', { name: /^Details of / })).toBeNull()
    expect(heading('Installed plugins')).toBeInTheDocument()
    // The page claimed that Escape: the dialog must not have seen a free one.
    expect(escapes).not.toContain(false)
  })

  it('a focused button keeps its own Enter', async () => {
    await shown(mixed())
    fireEvent.click(rowById(ONE)!)
    const off = chip('Off')
    off.focus()
    expect(press('Enter', off)).toBe(true)
    expect(screen.queryByRole('region', { name: /^Details of / })).toBeNull()
  })

  it('leaves Escape to the dialog when there is nothing here to close', async () => {
    await shown(mixed())
    fireEvent.click(rowById(ONE)!)
    press('Escape', search())
    expect(escapes).toEqual([false])
  })

  it('Escape closes the Install… menu first', async () => {
    await shown(fake([row(ONE, 'One')], { tier: 'desktop', devMode: true }))
    fireEvent.click(within(center()).getByRole('button', { name: 'Install…' }))
    expect(screen.getByRole('button', { name: 'From file…' })).toBeInTheDocument()
    press('Escape', screen.getByRole('button', { name: 'From file…' }))
    expect(screen.queryByRole('button', { name: 'From file…' })).toBeNull()
    expect(escapes).not.toContain(false)
  })

  it('no arrow or Enter acts behind an open sheet', async () => {
    await shown(fake([row(ONE, 'One', { enabled: false }), row(TWO, 'Two')]))
    fireEvent.click(rowById(TWO)!)
    fireEvent.click(screen.getByRole('switch', { name: 'Turn One on or off' }))
    const dialog = await screen.findByRole('dialog')
    const before = selected()
    press('ArrowDown', within(dialog).getByRole('button', { name: 'Cancel' }))
    press('ArrowUp', document.body)
    press('Enter', document.body)
    expect(selected()).toEqual(before)
    expect(screen.queryByRole('region', { name: /^Details of / })).toBeNull()
  })
})

describe('a question whose plugin leaves the screen', () => {
  /** Two installed plugins with One's Uninstall question open. */
  async function asking() {
    const rows = [row(ONE, 'One'), row(TWO, 'Two')]
    const f = fake(rows)
    f.inst.setEnabled.mockImplementation(async (_id: string, on: boolean) => {
      f.set([row(ONE, 'One', { enabled: on }), rows[1]])
      return []
    })
    await shown(f)
    fireEvent.click(within(await selectPlugin('One')).getByRole('button', { name: 'Uninstall' }))
    expect(screen.getByRole('group', { name: 'Uninstall One?' })).toBeInTheDocument()
    await waitFor(() => expect(isLocked()).toBe(true))
    return f
  }
  const question = () => screen.queryByRole('group', { name: 'Uninstall One?' })

  /** Nothing is asked, nothing stays locked, and the arrows work. */
  async function free() {
    await waitFor(() => expect(question()).toBeNull())
    await waitFor(() => expect(isLocked()).toBe(false))
    ;(document.activeElement as HTMLElement | null)?.blur()
    press('ArrowDown', document.body)
    expect(selected()).toEqual([TWO])
  }

  it('is dropped by a chip that hides the plugin', async () => {
    const f = await asking()
    // One is on: "Off" hides it, so give the chip a row to leave.
    f.set([row(ONE, 'One'), row(TWO, 'Two', { enabled: false })])
    // The list is read again before it shows Two turned off.
    await waitFor(() => expect(within(rowById(TWO)!).getByRole('switch')).not.toBeChecked())
    fireEvent.click(chip('Off'))
    await free()
    fireEvent.click(chip('All'))
    fireEvent.click(rowById(ONE)!)
    expect(question()).toBeNull()
  })

  it('is dropped by a search that hides the plugin', async () => {
    await asking()
    type('two')
    await free()
    type('')
    fireEvent.click(rowById(ONE)!)
    expect(question()).toBeNull()
  })

  it('is dropped when the row is turned off under the "On" chip', async () => {
    await asking()
    fireEvent.click(chip('On'))
    expect(question()).toBeInTheDocument()
    fireEvent.click(within(rowById(ONE)!).getByRole('switch', { name: 'Turn One on or off' }))
    await waitFor(() => expect(rowById(ONE)).toBeNull())
    await free()
    fireEvent.click(chip('All'))
    fireEvent.click(rowById(ONE)!)
    expect(question()).toBeNull()
  })

  it('is dropped when another window removes the plugin', async () => {
    const f = await asking()
    f.set([row(TWO, 'Two')])
    await waitFor(() => expect(rowById(ONE)).toBeNull())
    await free()
  })

  it('a roll back question is dropped when another window removes the plugin', async () => {
    const f = fake([row(ONE, 'One', { version: '2.0.0' }, { previous_version: '1.0.0' }), row(TWO, 'Two')])
    Object.assign(f.inst, {
      previous: vi.fn(async () => ({
        installed: (row(ONE, 'One') as Row).installed,
        manifest: { id: ONE, name: 'One', version: '1.0.0' },
      })),
    })
    await shown(f)
    await openDetails('One')
    fireEvent.click(await screen.findByRole('button', { name: 'Roll back to 1.0.0' }))
    await screen.findByRole('group', { name: 'Go back to 1.0.0?' })
    await waitFor(() => expect(isLocked()).toBe(true))
    f.set([row(TWO, 'Two')])
    await waitFor(() => expect(screen.queryByRole('region', { name: /^Details of / })).toBeNull())
    await waitFor(() => expect(isLocked()).toBe(false))
    press('ArrowDown', document.body)
    expect(selected()).toEqual([TWO])
  })
})

describe('Enter on a focused row', () => {
  it.each(['list', 'grid'] as const)('opens the Details of that row and selects it, not of the selected one (%s)', async (which) => {
    localStorage.setItem('hew.plugins.view.installed', which)
    await shown(mixed())
    fireEvent.click(rowById(ONE)!)
    rowById(TWO)!.focus()
    press('Enter', rowById(TWO)!)
    expect(screen.getByRole('region', { name: 'Details of Stair Maker' })).toBeInTheDocument()
    press('Escape')
    expect(selected()).toEqual([TWO])
  })

  it('opens its Details with nothing selected', async () => {
    await shown(mixed())
    rowById(TWO)!.focus()
    press('Enter', rowById(TWO)!)
    expect(screen.getByRole('region', { name: 'Details of Stair Maker' })).toBeInTheDocument()
  })
})

describe('installing from a file', () => {
  it('on the web, the sidebar link opens the file chooser', async () => {
    await shown(fake([row(ONE, 'One')]))
    const input = screen.getByLabelText('Plugin package') as HTMLInputElement
    const click = vi.spyOn(input, 'click')
    fireEvent.click(within(sidebar()).getByRole('button', { name: 'Install from a file…' }))
    expect(click).toHaveBeenCalledTimes(1)
  })

  it('on the desktop, it goes straight to the picker, from the sidebar and the empty state', async () => {
    const f = fake([], { tier: 'desktop' })
    mountSide({ installer: f.inst })
    await screen.findByText('No plugins are installed.')
    f.inst.pickAndStage.mockResolvedValue(null)
    fireEvent.click(within(sidebar()).getByRole('button', { name: 'Install from a file…' }))
    await waitFor(() => expect(f.inst.pickAndStage).toHaveBeenLastCalledWith('file'))
    await waitFor(() => expect(within(center()).getByRole('button', { name: 'Install from a file…' })).toBeEnabled())
    fireEvent.click(within(center()).getByRole('button', { name: 'Install from a file…' }))
    await waitFor(() => expect(f.inst.pickAndStage).toHaveBeenCalledTimes(2))
  })
})

describe('the lock the dialog is told of', () => {
  it('is off while nothing is open', async () => {
    await shown(mixed())
    fireEvent.click(rowById(ONE)!)
    expect(isLocked()).toBe(false)
  })

  it('holds from the stage to the sheet\'s end', async () => {
    const f = fake([row(TWO, 'Two')], { tier: 'desktop' })
    let staged: (v: PendingView) => void = () => undefined
    f.inst.pickAndStage.mockImplementation(() => new Promise<PendingView>((resolve) => (staged = resolve)))
    await shown(f)
    fireEvent.click(within(sidebar()).getByRole('button', { name: 'Install from a file…' }))
    await waitFor(() => expect(isLocked()).toBe(true))
    await act(async () => staged({ token: 'tok', consent }))
    expect(await screen.findByRole('dialog')).toBeInTheDocument()
    expect(isLocked()).toBe(true)
    fireEvent.click(within(screen.getByRole('dialog')).getByRole('button', { name: 'Cancel' }))
    await waitFor(() => expect(isLocked()).toBe(false))
  })

  it('holds while the turn-on question and the uninstall question are open', async () => {
    await shown(fake([row(TWO, 'Two', { enabled: false })]))
    fireEvent.click(screen.getByRole('switch', { name: 'Turn Two on or off' }))
    await screen.findByRole('dialog')
    expect(isLocked()).toBe(true)
    fireEvent.click(screen.getByRole('button', { name: 'Cancel' }))
    await waitFor(() => expect(isLocked()).toBe(false))
    await selectPlugin('Two')
    fireEvent.click(screen.getByRole('button', { name: 'Uninstall' }))
    await waitFor(() => expect(isLocked()).toBe(true))
    fireEvent.click(screen.getByRole('button', { name: 'Keep it' }))
    await waitFor(() => expect(isLocked()).toBe(false))
  })

  it('holds while the rollback question is open', async () => {
    const f = fake([row(ONE, 'One', { version: '2.0.0' }, { previous_version: '1.0.0' })])
    Object.assign(f.inst, {
      previous: vi.fn(async () => ({
        installed: (row(ONE, 'One') as Row).installed,
        manifest: { id: ONE, name: 'One', version: '1.0.0', permissions: [] },
      })),
    })
    await shown(f)
    await openDetails('One')
    fireEvent.click(screen.getByRole('button', { name: 'Roll back to 1.0.0' }))
    await screen.findByRole('group', { name: 'Go back to 1.0.0?' })
    expect(isLocked()).toBe(true)
    fireEvent.click(screen.getByRole('button', { name: 'Keep this version' }))
    await waitFor(() => expect(isLocked()).toBe(false))
  })

  it.each([
    ['a switch', 'setEnabled'],
    ['an uninstall', 'uninstall'],
    ['a rollback', 'rollback'],
  ] as const)('holds while %s is in flight', async (_, call) => {
    const f = fake([row(ONE, 'One', { version: '2.0.0' }, { previous_version: '1.0.0' })], { tier: 'desktop' })
    let finish: () => void = () => undefined
    f.inst[call].mockImplementation((() => new Promise<never>((resolve) => (finish = () => resolve([] as never)))) as never)
    await shown(f)
    if (call === 'setEnabled') fireEvent.click(screen.getByRole('switch', { name: 'Turn One on or off' }))
    if (call === 'uninstall') {
      await selectPlugin('One')
      fireEvent.click(screen.getByRole('button', { name: 'Uninstall' }))
    }
    if (call === 'rollback') {
      await openDetails('One')
      fireEvent.click(screen.getByRole('button', { name: 'Roll back to 1.0.0' }))
    }
    await waitFor(() => expect(f.inst[call]).toHaveBeenCalled())
    await waitFor(() => expect(isLocked()).toBe(true))
    await act(async () => finish())
    await waitFor(() => expect(isLocked()).toBe(false))
  })
})
