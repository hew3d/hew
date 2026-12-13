// The update mark and notice: INDEX-PLAN I53 and I54.

import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest'
import { act, cleanup, render, screen, waitFor } from '@testing-library/react'
import { requiresPreview } from '../test/requiresPreview'
import { indexView, listedPlugin, offer } from './indexViewKit'
import type { IndexView, PluginInstaller } from './types'
import { announceUpdates, useUpdateCount, watchPluginUpdates, writeUpdates } from './updateMark'

beforeEach((ctx) => requiresPreview(ctx, 'plugins'))
beforeEach(() => localStorage.clear())
afterEach(() => {
  cleanup()
  localStorage.clear()
})

const announced = (): string[] => JSON.parse(localStorage.getItem('hew.plugin.updates-announced') ?? '[]') as string[]

/** A view in which each `[name, version]` has an update waiting. */
function updates(...entries: [string, string][]): IndexView {
  const rows = entries.map(([name, version]) => ({ id: `com.example.${name.toLowerCase()}`, name, offer: offer('update', { version }) }))
  return indexView({
    plugins: rows.map((r) => listedPlugin(r.id, r.name, { version: r.offer.version, offer: r.offer })),
    installed: rows.map((r) => ({ id: r.id, offer: r.offer, previousBlocked: false })),
    updates: rows.length,
  })
}

function Count() {
  return <div data-testid="count">{useUpdateCount()}</div>
}

describe('the count (I53)', () => {
  it('is read from localStorage, and follows this window and the others', () => {
    localStorage.setItem('hew.plugin.updates', '2')
    render(<Count />)
    expect(screen.getByTestId('count')).toHaveTextContent('2')
    act(() => writeUpdates(updates(['Alpha', '1.2.0'])))
    expect(screen.getByTestId('count')).toHaveTextContent('1')
    act(() => {
      localStorage.setItem('hew.plugin.updates', '3')
      window.dispatchEvent(new StorageEvent('storage', { key: 'hew.plugin.updates', newValue: '3' }))
    })
    expect(screen.getByTestId('count')).toHaveTextContent('3')
  })

  it('is zero while the list is off', () => {
    writeUpdates({ ...updates(['Alpha', '1.2.0']), state: 'off' })
    expect(localStorage.getItem('hew.plugin.updates')).toBe('0')
  })
})

describe('the notice (I54)', () => {
  it('names the plugin and version once, and again for a newer version', () => {
    const toast = vi.fn()
    announceUpdates(updates(['Alpha', '1.2.0']), toast)
    expect(toast).toHaveBeenCalledTimes(1)
    expect(toast).toHaveBeenLastCalledWith('Alpha 1.2.0 is available. Update in Settings > Plugins.')
    expect(announced()).toContain('com.example.alpha@1.2.0')
    announceUpdates(updates(['Alpha', '1.2.0']), toast)
    expect(toast).toHaveBeenCalledTimes(1)
    announceUpdates(updates(['Alpha', '1.3.0']), toast)
    expect(toast).toHaveBeenCalledTimes(2)
    expect(toast).toHaveBeenLastCalledWith('Alpha 1.3.0 is available. Update in Settings > Plugins.')
  })

  it('marks a version announced only once the window says it was shown', () => {
    const marks: (() => void)[] = []
    const toast = vi.fn(() => (mark: () => void) => void marks.push(mark))
    const pending = new Set<string>()
    announceUpdates(updates(['Alpha', '1.2.0']), toast, pending)
    announceUpdates(updates(['Alpha', '1.2.0']), toast, pending)
    expect(toast).toHaveBeenCalledTimes(1)
    expect(announced()).toEqual([])
    marks[0]()
    expect(announced()).toEqual(['com.example.alpha@1.2.0'])
  })

  it('is one toast naming at most three plugins', () => {
    const toast = vi.fn()
    announceUpdates(updates(['Alpha', '1.1.0'], ['Beta', '1.1.0'], ['Gamma', '1.1.0'], ['Delta', '1.1.0']), toast)
    expect(toast).toHaveBeenCalledTimes(1)
    const message = toast.mock.calls[0][0] as string
    expect(['Alpha', 'Beta', 'Gamma', 'Delta'].filter((n) => message.includes(n))).toHaveLength(3)
    expect(message).toContain('Update in Settings > Plugins.')
  })

  it('is for update offers only', () => {
    const toast = vi.fn()
    announceUpdates(
      indexView({
        plugins: [listedPlugin('com.example.alpha', 'Alpha')],
        installed: [{ id: 'com.example.alpha', offer: offer('replace', { version: '1.0.0', reason: 'No.' }), previousBlocked: false }],
        updates: 1,
      }),
      toast,
    )
    announceUpdates(indexView(), toast)
    expect(toast).not.toHaveBeenCalled()
  })
})

describe('the host’s watch (I53, I54)', () => {
  function fake(initial: IndexView) {
    let current = initial
    const listeners = new Set<() => void>()
    const inst = {
      indexView: vi.fn(async () => current),
      indexRefresh: vi.fn(async () => current),
      onChanged: (fn: () => void) => {
        listeners.add(fn)
        return () => void listeners.delete(fn)
      },
    }
    return {
      inst: inst as unknown as PluginInstaller & typeof inst,
      set: (next: IndexView) => (current = next),
      changed: () => listeners.forEach((l) => l()),
      listeners,
    }
  }

  it('writes the count and announces now and after each change, without fetching', async () => {
    const f = fake(updates(['Alpha', '1.2.0']))
    const toast = vi.fn()
    const stop = watchPluginUpdates(f.inst, toast)
    await waitFor(() => expect(toast).toHaveBeenCalledTimes(1))
    expect(localStorage.getItem('hew.plugin.updates')).toBe('1')
    f.set(updates(['Alpha', '1.2.0'], ['Beta', '2.0.0']))
    f.changed()
    await waitFor(() => expect(toast).toHaveBeenCalledTimes(2))
    expect(toast).toHaveBeenLastCalledWith('Beta 2.0.0 is available. Update in Settings > Plugins.')
    expect(localStorage.getItem('hew.plugin.updates')).toBe('2')
    f.set(indexView())
    f.changed()
    await waitFor(() => expect(localStorage.getItem('hew.plugin.updates')).toBe('0'))
    expect(f.inst.indexRefresh).not.toHaveBeenCalled()
    stop()
    expect(f.listeners.size).toBe(0)
  })

  it('announces what another window’s fetch found, from its mark', async () => {
    const f = fake(indexView())
    const toast = vi.fn()
    const stop = watchPluginUpdates(f.inst, toast)
    await waitFor(() => expect(f.inst.indexView).toHaveBeenCalled())
    f.set(updates(['Alpha', '1.2.0']))
    localStorage.setItem('hew.plugin.updates', '1')
    window.dispatchEvent(new StorageEvent('storage', { key: 'hew.plugin.updates', newValue: '1' }))
    await waitFor(() => expect(toast).toHaveBeenCalledWith('Alpha 1.2.0 is available. Update in Settings > Plugins.'))
    stop()
  })
})
