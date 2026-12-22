// @vitest-environment jsdom
/* oxlint-disable lingui/no-unlocalized-strings -- test data and the sheet's English copy. */
// Plugins that require other plugins, on the web Plugins side and in Shop
// Mode: the uninstall question names the dependents, and a plugin whose
// requirement is missing or off has its switch disabled with the reason.

import { createRef } from 'react'
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest'
import { act, cleanup, fireEvent, render, screen, waitFor, within } from '@testing-library/react'
import { requiresPreview } from '../test/requiresPreview'
import { indexView, installedRow, listedPlugin } from './indexViewKit'
import { mountSide, releaseKeys, rowOf, selectPlugin } from './pluginsSideKit'
import { ShopPluginManager } from './ShopPluginManager'
import { makeWebInstaller } from './installer'
import { FakeDir, linkedChannels } from '../test/opfsFake'
import { fakeWasm, pluginFile } from './testKit'
import type { Listed, PluginInstaller } from './types'

beforeEach((ctx) => requiresPreview(ctx, 'plugins'))
beforeEach(() => localStorage.clear())
afterEach(() => {
  releaseKeys()
  cleanup()
  vi.restoreAllMocks()
  localStorage.clear()
})

const BASE = 'com.example.base'
const MID = 'com.example.mid'
const TOP = 'com.example.top'
const OFF = 'com.example.off'

const needs = (names: string[], wrong_version: string[] = []) => ({ reason: 'needs_plugin', names, wrong_version })

function plugin(
  id: string,
  name: string,
  over: { enabled?: boolean; requires?: string[]; version?: string; range?: string; block?: ReturnType<typeof needs> } = {},
): Listed {
  const l = installedRow(id, name, { enabled: over.enabled ?? true, version: over.version ?? '1.0.0', source: { kind: 'file', name: 'x.hewplugin' } })
  if (l.kind === 'installed') l.manifest.requires = (over.requires ?? []).map((r) => ({ id: r, range: over.range ?? '*' }))
  return { ...l, enable_block: over.block ?? null } as unknown as Listed
}

function fake(initial: Listed[], listed: ReturnType<typeof listedPlugin>[] = []) {
  let rows = initial
  const listeners = new Set<() => void>()
  const inst = {
    tier: 'web' as const,
    list: vi.fn(async () => rows),
    setEnabled: vi.fn(async (): Promise<string[]> => []),
    uninstall: vi.fn(async (_id: string) => undefined),
    iconUrl: vi.fn(async (): Promise<string | null> => null),
    onChanged: vi.fn((fn: () => void) => {
      listeners.add(fn)
      return () => void listeners.delete(fn)
    }),
  }
  if (listed.length > 0) {
    const view = indexView({ plugins: listed })
    Object.assign(inst, { indexView: async () => view, indexRefresh: async () => view, indexIcon: async () => null })
  }
  return {
    inst: inst as unknown as PluginInstaller & typeof inst,
    set: (next: Listed[]) => {
      rows = next
      act(() => listeners.forEach((l) => l()))
    },
  }
}

const family = () => [
  plugin(BASE, 'Alpha Base'),
  plugin(MID, 'Middle One', { requires: [BASE] }),
  plugin(TOP, 'Highest One', { requires: [MID] }),
  plugin(OFF, 'Sleeping One', { requires: [BASE], enabled: false }),
]

async function card(id: string): Promise<HTMLElement> {
  return waitFor(() => {
    const el = document.querySelector<HTMLElement>(`[data-plugin-row="${id}"]`)
    expect(el).not.toBeNull()
    return el!
  })
}

/** Each surface: how to mount it, and how to reach a plugin's controls. */
const surfaces = [
  {
    surface: 'the web Plugins side',
    mount: (inst: PluginInstaller) => void mountSide({ installer: inst }),
    controls: async (_id: string, name: string) => selectPlugin(name),
    row: async (_id: string, name: string) => rowOf(name),
  },
  {
    surface: 'Shop Mode',
    mount: (inst: PluginInstaller) =>
      void render(<ShopPluginManager orientation="portrait" containerRef={createRef<HTMLDivElement>()} onClose={() => {}} installer={inst} />),
    controls: async (id: string) => card(id),
    row: async (id: string) => card(id),
  },
]

describe.each(surfaces)('on $surface', ({ mount, controls, row }) => {
  async function askToRemoveBase() {
    const f = fake(family())
    mount(f.inst)
    const at = await controls(BASE, 'Alpha Base')
    fireEvent.click(within(at).getByRole('button', { name: 'Uninstall' }))
    return { f, question: screen.getByRole('group', { name: 'Uninstall Alpha Base?' }) }
  }

  it('the uninstall question names every enabled dependent and says it is turned off', async () => {
    const { f, question } = await askToRemoveBase()
    expect(question).toHaveTextContent('Middle One')
    expect(question).toHaveTextContent('Highest One')
    expect(question).toHaveTextContent(/turned off/i)
    expect(question).not.toHaveTextContent('Sleeping One')
    fireEvent.click(within(question).getByRole('button', { name: 'Keep it' }))
    expect(f.inst.uninstall).not.toHaveBeenCalled()
    expect(f.inst.setEnabled).not.toHaveBeenCalled()
  })

  it('Uninstall in that question removes the plugin in one call', async () => {
    const { f, question } = await askToRemoveBase()
    expect(question).toHaveTextContent('Middle One')
    fireEvent.click(within(question).getByRole('button', { name: 'Uninstall' }))
    await waitFor(() => expect(f.inst.uninstall).toHaveBeenCalledWith(BASE, [MID, TOP]))
  })

  // Another tab turns a dependent on while the question is open, and the
  // click lands behind that change: what it turns off was never named.
  it('asks again when a dependent was turned on between the question and the removal', async () => {
    let tail: Promise<unknown> = Promise.resolve()
    const locks = {
      request<T>(_name: string, callback: () => Promise<T>): Promise<T> {
        const run = tail.then(callback)
        tail = run.catch(() => undefined)
        return run
      },
    }
    const root = new FakeDir('opfs-root')
    let tokens = 0
    const tab = (channel: BroadcastChannel) =>
      makeWebInstaller({
        wasm: async () => fakeWasm(),
        opfsRoot: async () => root as unknown as FileSystemDirectoryHandle,
        channel,
        storage: null,
        token: () => String(++tokens).padStart(32, '0'),
        hewVersion: () => '1.5.0',
        locks,
        listUrl: '',
      })
    const [chanA, chanB] = linkedChannels()
    const here = tab(chanA)
    const there = tab(chanB)
    for (const over of [{ id: BASE, name: 'Alpha Base' }, { id: MID, name: 'Middle One', requires: [{ id: BASE, range: '*' }] }]) {
      const staged = await here.stageFile!(pluginFile(over))
      await here.commit(staged.token, true)
    }
    await here.setEnabled(MID, false)
    mount(here)
    const at = await controls(BASE, 'Alpha Base')
    fireEvent.click(within(at).getByRole('button', { name: 'Uninstall' }))
    const question = screen.getByRole('group', { name: 'Uninstall Alpha Base?' })
    expect(question).not.toHaveTextContent('Middle One')

    let release!: () => void
    void locks.request('held', () => new Promise<void>((resolve) => (release = resolve)))
    const turnedOn = there.setEnabled(MID, true)
    fireEvent.click(within(question).getByRole('button', { name: 'Uninstall' }))
    await act(async () => {
      await new Promise((resolve) => setTimeout(resolve, 0))
      release()
      await turnedOn
    })

    // Behind the removal in the lock's queue.
    await act(() => locks.request('after', async () => undefined))
    const rows = await there.list()
    expect(rows.map((l) => (l.kind === 'installed' ? [l.installed.id, l.installed.enabled] : [l.id]))).toEqual([
      [BASE, true],
      [MID, true],
    ])
    await waitFor(() => expect(screen.getByRole('group', { name: 'Uninstall Alpha Base?' })).toHaveTextContent('Middle One'))
  })

  it('a plugin whose requirement is off has a disabled switch that says so', async () => {
    const blocked = plugin(MID, 'Middle One', { requires: [BASE], enabled: false, block: needs([BASE]) })
    const f = fake([plugin(BASE, 'Alpha Base', { enabled: false }), blocked])
    mount(f.inst)
    const mid = await row(MID, 'Middle One')
    expect(within(mid).getByRole('switch', { name: 'Turn Middle One on or off' })).toBeDisabled()
    expect(mid).toHaveTextContent('Needs Alpha Base')
    // The requirement is on again: the switch enables.
    f.set([plugin(BASE, 'Alpha Base'), plugin(MID, 'Middle One', { requires: [BASE], enabled: false })])
    await waitFor(async () => {
      const again = await row(MID, 'Middle One')
      expect(within(again).getByRole('switch', { name: 'Turn Middle One on or off' })).toBeEnabled()
      expect(again).not.toHaveTextContent('Needs Alpha Base')
    })
  })

  it('a plugin whose requirement is not installed names it by its id', async () => {
    const f = fake([plugin(MID, 'Middle One', { requires: [BASE], enabled: false, block: needs([BASE]) })])
    mount(f.inst)
    const mid = await row(MID, 'Middle One')
    expect(within(mid).getByRole('switch', { name: 'Turn Middle One on or off' })).toBeDisabled()
    expect(mid).toHaveTextContent(`Needs ${BASE}`)
  })

  it('keeps the name of a requirement it had while it was installed, after that is uninstalled', async () => {
    const f = fake([plugin(BASE, 'Alpha Base'), plugin(MID, 'Middle One', { requires: [BASE] })])
    mount(f.inst)
    await row(MID, 'Middle One')
    f.set([plugin(MID, 'Middle One', { requires: [BASE], enabled: false, block: needs([BASE]) })])
    await waitFor(async () => expect(await row(MID, 'Middle One')).toHaveTextContent('Needs Alpha Base'))
    expect(await row(MID, 'Middle One')).not.toHaveTextContent(`Needs ${BASE}`)
  })

  const switchOf = (at: HTMLElement) => within(at).getByRole('switch', { name: 'Turn Middle One on or off' })

  it('names a requirement that is not installed but is on the list', async () => {
    const f = fake(
      [plugin(MID, 'Middle One', { requires: [BASE], enabled: false, block: needs([BASE]) })],
      [listedPlugin(BASE, 'Listed Base')],
    )
    mount(f.inst)
    await waitFor(async () => expect(await row(MID, 'Middle One')).toHaveTextContent('Needs Listed Base'))
    expect(switchOf(await row(MID, 'Middle One'))).toBeDisabled()
  })

  it('a requirement at the wrong version is said to need a different version', async () => {
    const f = fake([plugin(BASE, 'Alpha Base', { version: '2.0.0' }), plugin(MID, 'Middle One', { requires: [BASE], range: '^1', enabled: false, block: needs([], [BASE]) })])
    mount(f.inst)
    const mid = await row(MID, 'Middle One')
    expect(switchOf(mid)).toBeDisabled()
    expect(mid).toHaveTextContent('Needs a different version of Alpha Base')
    expect(mid).not.toHaveTextContent('Needs Alpha Base')
  })

  it('says both when one requirement is off and another is at the wrong version', async () => {
    const f = fake([
      plugin(BASE, 'Alpha Base', { version: '2.0.0' }),
      plugin(TOP, 'Highest One', { enabled: false }),
      plugin(MID, 'Middle One', { requires: [BASE, TOP], enabled: false, block: needs([TOP], [BASE]) }),
    ])
    mount(f.inst)
    const mid = await row(MID, 'Middle One')
    expect(switchOf(mid)).toBeDisabled()
    expect(mid).toHaveTextContent('Needs Highest One')
    expect(mid).toHaveTextContent('Needs a different version of Alpha Base')
  })

  // The store decides; the page judges no requirement of its own.
  it('the switch follows the row field alone', async () => {
    const f = fake([plugin(MID, 'Middle One', { requires: [BASE], enabled: false })])
    mount(f.inst)
    const mid = await row(MID, 'Middle One')
    expect(switchOf(mid)).toBeEnabled()
    expect(mid).not.toHaveTextContent(/Needs /)
    f.set([plugin(BASE, 'Alpha Base'), plugin(MID, 'Middle One', { enabled: false, block: needs([BASE]) })])
    await waitFor(async () => expect(switchOf(await row(MID, 'Middle One'))).toBeDisabled())
  })

  it('a plugin that is on without its requirement can still be turned off', async () => {
    const f = fake([plugin(MID, 'Middle One', { requires: [BASE] })])
    mount(f.inst)
    const mid = await row(MID, 'Middle One')
    expect(within(mid).getByRole('switch', { name: 'Turn Middle One on or off' })).toBeEnabled()
  })
})
