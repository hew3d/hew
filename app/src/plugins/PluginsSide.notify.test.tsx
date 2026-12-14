// What the Plugins side does when told the store or the list changed: it reads
// the view again and fetches nothing. After a version that is no longer there
// it fetches once (I31). The oracles of `PluginsPane.notify.test.tsx`; the
// second is told through an installed plugin's update and through an entry of
// the plugin list view.

import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest'
import { act, cleanup, fireEvent, screen, waitFor, within } from '@testing-library/react'
import { requiresPreview } from '../test/requiresPreview'
import { indexView, installedRow, listedPlugin, MINUTE, offer } from './indexViewKit'
import { PluginError } from './pluginError'
import { mountSide, releaseKeys, selectPlugin, sideRow } from './pluginsSideKit'
import type { IndexView, Listed, PluginInstaller } from './types'

beforeEach((ctx) => requiresPreview(ctx, 'plugins'))
beforeEach(() => localStorage.clear())
afterEach(() => {
  cleanup()
  releaseKeys()
  localStorage.clear()
})

const ALPHA = 'com.example.alpha'

function fake(initial: IndexView, rows: Listed[] = []) {
  let current = initial
  const listeners = new Set<() => void>()
  const inst = {
    tier: 'web',
    list: vi.fn(async () => rows),
    iconUrl: vi.fn(async () => null),
    onChanged: (fn: () => void) => {
      listeners.add(fn)
      return () => void listeners.delete(fn)
    },
    indexView: vi.fn(async () => current),
    indexRefresh: vi.fn(async () => current),
    indexIcon: vi.fn(async () => null),
    stageIndex: vi.fn(),
  }
  return {
    inst: inst as unknown as PluginInstaller & typeof inst,
    set: (next: IndexView) => (current = next),
    changed: () => act(() => listeners.forEach((l) => l())),
  }
}

const view = (over: Partial<IndexView> = {}) => indexView({ plugins: [listedPlugin(ALPHA, 'Alpha')], ...over })

describe('the Plugins side when the list or the store changes', () => {
  it('reads the view again and fetches nothing, however old the list is', async () => {
    const f = fake(view())
    mountSide({ installer: f.inst })
    await waitFor(() => expect(sideRow('Hew plugin list')).toHaveTextContent('1'))
    const reads = f.inst.indexView.mock.calls.length
    f.set(view({ fetchedAt: Date.now() - 60 * MINUTE }))
    f.changed()
    f.changed()
    await waitFor(() => expect(f.inst.indexView.mock.calls.length).toBeGreaterThan(reads))
    expect(f.inst.indexRefresh).not.toHaveBeenCalled()
  })

  it('fetches once after install_not_on_list, and the pane says why', async () => {
    const updating = (version: string, kind: 'update' | 'needsPlugin') =>
      view({
        installed: [
          {
            id: ALPHA,
            previousBlocked: false,
            offer: offer(kind, { version, needsPlugins: kind === 'update' ? [] : [{ id: 'com.example.base', name: 'Base', range: '^1' }] }),
          },
        ],
        updates: kind === 'update' ? 1 : 0,
      })
    const f = fake(updating('1.2.0', 'update'), [installedRow(ALPHA, 'Alpha')])
    f.inst.stageIndex.mockImplementation(async () => {
      f.set(updating('1.2.0', 'needsPlugin'))
      throw new PluginError('install_not_on_list', 'This version is no longer available.')
    })
    mountSide({ installer: f.inst })
    const p = await selectPlugin('Alpha')
    fireEvent.click(await within(p).findByRole('button', { name: 'Update to 1.2.0' }))
    await waitFor(() => expect(p).toHaveTextContent('Version 1.2.0 needs Base.'))
    expect(f.inst.indexRefresh).toHaveBeenCalledTimes(1)
    expect(f.inst.stageIndex).toHaveBeenCalledTimes(1)
    expect(screen.queryByText('This version is no longer available.')).toBeNull()
  })

  it('fetches once after install_not_on_list, and the listed entry says why', async () => {
    const f = fake(view())
    f.inst.stageIndex.mockImplementation(async () => {
      f.set(
        view({
          plugins: [
            listedPlugin(ALPHA, 'Alpha', {
              offer: offer('needsPlugin', { version: '1.2.0', needsPlugins: [{ id: 'com.example.base', name: 'Base', range: '^1' }] }),
            }),
          ],
        }),
      )
      throw new PluginError('install_not_on_list', 'This version is no longer available.')
    })
    mountSide({ installer: f.inst })
    fireEvent.click(sideRow('Hew plugin list'))
    const entry = () =>
      waitFor(() => {
        const el = document.querySelector<HTMLElement>(`[data-plugin-listed="${ALPHA}"]`)
        expect(el).not.toBeNull()
        return el!
      })
    fireEvent.click(within(await entry()).getByRole('button', { name: 'Install' }))
    await waitFor(async () => expect(await entry()).toHaveTextContent('Needs Base. Install that first.'))
    for (const button of within(await entry()).queryAllByRole('button', { name: 'Install' })) expect(button).toBeDisabled()
    fireEvent.click(await entry())
    expect(within(screen.getByRole('complementary', { name: 'Selected plugin' })).getByRole('button', { name: 'Install' })).toBeDisabled()
    expect(f.inst.indexRefresh).toHaveBeenCalledTimes(1)
    expect(f.inst.stageIndex).toHaveBeenCalledTimes(1)
    expect(screen.queryByText('This version is no longer available.')).toBeNull()
  })
})
