// @vitest-environment jsdom
/* oxlint-disable lingui/no-unlocalized-strings -- test data and the sheet's English copy. */
// Roll back is blocked before the click, with the reason beside it, on the
// web Plugins side (the Details page) and in Shop Mode.

import { createRef } from 'react'
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest'
import { act, cleanup, fireEvent, render, screen, waitFor, within } from '@testing-library/react'
import { requiresPreview } from '../test/requiresPreview'
import { indexView, installedRecord, installedRow, listedPlugin } from './indexViewKit'
import { center, mountSide, openDetails, releaseKeys } from './pluginsSideKit'
import { ShopPluginManager } from './ShopPluginManager'
import type { Installed, Listed, PluginInstaller } from './types'

beforeEach((ctx) => requiresPreview(ctx, 'plugins'))
beforeEach(() => localStorage.clear())
afterEach(() => {
  releaseKeys()
  cleanup()
  vi.restoreAllMocks()
  localStorage.clear()
})

const ONE = 'com.example.one'
const ROLL_BACK = 'Roll back to 1.0.0'

function one(rollback_block: unknown, over: { previous?: string | null; dir?: boolean } = {}): Listed {
  const row = installedRow(
    ONE,
    'Alpha',
    { version: '2.0.0', source: over.dir ? { kind: 'dir', path: '/home/me/alpha' } : { kind: 'file', name: 'x.hewplugin' } },
    { previous_version: over.previous === undefined ? '1.0.0' : over.previous },
  )
  return { ...row, rollback_block } as unknown as Listed
}

function fake(initial: Listed[], listed: ReturnType<typeof listedPlugin>[] = []) {
  let rows = initial
  const listeners = new Set<() => void>()
  const inst = {
    tier: 'web' as const,
    list: vi.fn(async () => rows),
    setEnabled: vi.fn(async (): Promise<string[]> => []),
    uninstall: vi.fn(async (_id: string) => undefined),
    rollback: vi.fn(async (id: string): Promise<Installed> => installedRecord(id)),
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

/** Each surface: mounted, answering the element that holds Roll back. */
const surfaces = [
  {
    surface: 'the web Plugins side',
    open: async (inst: PluginInstaller): Promise<() => HTMLElement> => {
      mountSide({ installer: inst })
      await openDetails('Alpha')
      return center
    },
  },
  {
    surface: 'Shop Mode',
    open: async (inst: PluginInstaller): Promise<() => HTMLElement> => {
      render(<ShopPluginManager orientation="portrait" containerRef={createRef<HTMLDivElement>()} onClose={() => {}} installer={inst} />)
      const find = () => document.querySelector<HTMLElement>(`[data-plugin-row="${ONE}"]`)
      await waitFor(() => expect(find()).not.toBeNull())
      return () => find()!
    },
  },
]

const reasons = [
  { block: { reason: 'needs_hew' }, says: /needs a newer Hew/i },
  { block: { reason: 'needs_plugin', names: ['com.example.dep', 'com.example.other'] }, says: /needs com\.example\.dep(,| and) .{0,4}com\.example\.other/i },
  { block: { reason: 'command_name_taken', name: 'com.example.one.run' }, says: /command name .{0,2}com\.example\.one\.run.{0,2} is taken/i },
  { block: { reason: 'blocked' }, says: /blocked/i },
  { block: { reason: 'dependency_cycle' }, says: /its earlier version and another plugin need each other/i },
]

describe.each(surfaces)('on $surface', ({ open }) => {
  const button = (at: HTMLElement) => within(at).getByRole('button', { name: ROLL_BACK })

  it.each(reasons)('$block.reason disables the button with its reason beside it', async ({ block, says }) => {
    const { inst } = fake([one(block)])
    const at = await open(inst)
    expect(button(at())).toBeDisabled()
    expect(at()).toHaveTextContent(says)
    fireEvent.click(button(at()))
    expect(inst.rollback).not.toHaveBeenCalled()
  })

  it('the button enables, and the reason goes, when the cause does', async () => {
    const f = fake([one({ reason: 'needs_hew' })])
    const at = await open(f.inst)
    expect(button(at())).toBeDisabled()
    f.set([one(null)])
    await waitFor(() => expect(button(at())).toBeEnabled())
    expect(at()).not.toHaveTextContent(/needs a newer Hew/i)
  })

  it('has no button without an earlier version', async () => {
    const { inst } = fake([one(null, { previous: null })])
    const at = await open(inst)
    expect(within(at()).queryByRole('button', { name: /^Roll back/ })).toBeNull()
  })

  it('a developer folder with a block shows the disabled button and reason', async () => {
    const { inst } = fake([one({ reason: 'needs_hew' }, { dir: true })])
    const at = await open(inst)
    expect(button(at())).toBeDisabled()
    expect(at()).toHaveTextContent(/needs a newer Hew/i)
  })

  it('names a needed plugin by its name when it is installed or listed', async () => {
    const dep = installedRow('com.example.dep', 'Dep Tools', { enabled: false })
    const { inst } = fake(
      [one({ reason: 'needs_plugin', names: ['com.example.dep', 'com.example.other'] }), dep],
      [listedPlugin('com.example.other', 'Other Tools')],
    )
    const at = await open(inst)
    await waitFor(() => expect(at()).toHaveTextContent(/needs Dep Tools(,| and) .{0,4}Other Tools/i))
    expect(button(at())).toBeDisabled()
  })

  it('the button is disabled while a roll back runs', async () => {
    const f = fake([one(null)])
    let finish: (record: Installed) => void = () => {}
    f.inst.rollback.mockImplementation(() => new Promise<Installed>((resolve) => (finish = resolve)))
    const at = await open(f.inst)
    fireEvent.click(button(at()))
    await waitFor(() => expect(f.inst.rollback).toHaveBeenCalledTimes(1))
    expect(button(at())).toBeDisabled()
    await act(async () => finish(installedRecord(ONE)))
    await waitFor(() => expect(screen.getByRole('button', { name: ROLL_BACK })).toBeEnabled())
  })
})
