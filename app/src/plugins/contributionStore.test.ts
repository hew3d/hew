/* oxlint-disable lingui/no-unlocalized-strings -- test data. */
/**
 * The contributions store: what a window's plugin host writes and the gated
 * layer that draws menus, toolbars and the palette reads.
 */

import { describe, expect, it, vi } from 'vitest'
import { createContributionStore, type ContributedPlugin } from './contributionStore'

const plugin = (id: string): ContributedPlugin => ({
  id,
  manifest: { id, name: id, version: '1.0.0' },
  state: 'enabled',
  blocked: null,
  icons: new Map(),
})

describe('the contributions store', () => {
  it('starts empty, and gives the same snapshot until something is published', () => {
    const store = createContributionStore()
    const empty = store.snapshot()
    expect(empty.plugins).toEqual([])
    expect(empty.names.size).toBe(0)
    expect(store.snapshot()).toBe(empty)
    store.publish({ plugins: [plugin('a.one')], names: new Map([['a.one', 'One']]) })
    const next = store.snapshot()
    expect(next).not.toBe(empty)
    expect(store.snapshot()).toBe(next)
  })

  it('orders plugins by id, by code point, whatever order they are published in', () => {
    const store = createContributionStore()
    store.publish({ plugins: ['com.b', 'com.a.two', 'com.a', 'com.a-one'].map(plugin), names: new Map() })
    expect(store.snapshot().plugins.map((p) => p.id)).toEqual(['com.a', 'com.a-one', 'com.a.two', 'com.b'])
  })

  it('tells each subscriber after the new snapshot is in place, until it unsubscribes', () => {
    const store = createContributionStore()
    const seen: number[] = []
    const stop = store.subscribe(() => seen.push(store.snapshot().plugins.length))
    const other = vi.fn()
    store.subscribe(other)
    store.publish({ plugins: [plugin('a.one')], names: new Map() })
    stop()
    store.publish({ plugins: [], names: new Map() })
    expect(seen).toEqual([1])
    expect(other).toHaveBeenCalledTimes(2)
  })
})
