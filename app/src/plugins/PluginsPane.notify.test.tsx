// What the pane does when told the store or the list changed: it reads the view
// again and fetches nothing. After a version that is no longer there it fetches
// once (I31).

import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest'
import { act, cleanup, fireEvent, render, screen, waitFor, within } from '@testing-library/react'
import { requiresPreview } from '../test/requiresPreview'
import { indexView, listedPlugin, MINUTE, offer } from './indexViewKit'
import { PluginError } from './pluginError'
import { PluginsPane } from './PluginsPane'
import type { IndexView, PluginInstaller } from './types'

beforeEach((ctx) => requiresPreview(ctx, 'plugins'))
beforeEach(() => localStorage.clear())
afterEach(() => {
  cleanup()
  localStorage.clear()
})

const ALPHA = 'com.example.alpha'

function fake(initial: IndexView) {
  let current = initial
  const listeners = new Set<() => void>()
  const inst = {
    tier: 'web',
    list: vi.fn(async () => []),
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

const row = () =>
  waitFor(() => {
    const el = document.querySelector<HTMLElement>(`[data-plugin-listed="${ALPHA}"]`)
    expect(el).not.toBeNull()
    return el!
  })

const view = (over: Partial<IndexView> = {}) => indexView({ plugins: [listedPlugin(ALPHA, 'Alpha')], ...over })

describe('the pane when the list or the store changes', () => {
  it('reads the view again and fetches nothing, however old the list is', async () => {
    const f = fake(view())
    render(<PluginsPane installer={f.inst} />)
    await row()
    const reads = f.inst.indexView.mock.calls.length
    f.set(view({ fetchedAt: Date.now() - 60 * MINUTE }))
    f.changed()
    f.changed()
    await waitFor(() => expect(f.inst.indexView.mock.calls.length).toBeGreaterThan(reads))
    expect(f.inst.indexRefresh).not.toHaveBeenCalled()
  })

  it('fetches once after install_not_on_list, and the row says why', async () => {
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
    render(<PluginsPane installer={f.inst} />)
    fireEvent.click(within(await row()).getByRole('button', { name: 'Install' }))
    await waitFor(async () => expect(await row()).toHaveTextContent('Needs Base. Install that first.'))
    expect(within(await row()).getByRole('button', { name: 'Install' })).toBeDisabled()
    expect(f.inst.indexRefresh).toHaveBeenCalledTimes(1)
    expect(f.inst.stageIndex).toHaveBeenCalledTimes(1)
    expect(screen.queryByText('This version is no longer available.')).toBeNull()
  })
})
