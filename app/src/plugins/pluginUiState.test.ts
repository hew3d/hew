// @vitest-environment jsdom
/* oxlint-disable lingui/no-unlocalized-strings -- test data. */
/**
 * Host-private UI state of plugins: whether a contributed toolbar is shown.
 * Kept in `localStorage` under `hew.pluginui.<id>/`, apart from anything a
 * plugin can read or write.
 */

import { readFileSync } from 'node:fs'
import { dirname, join, resolve } from 'node:path'
import { fileURLToPath } from 'node:url'
import { beforeEach, describe, expect, it, vi } from 'vitest'
import { removePluginUiState, setToolbarShown, subscribePluginUiState, sweepPluginUiState, toolbarShown } from './pluginUiState'

const ROOT = resolve(dirname(fileURLToPath(import.meta.url)), '../../..')
const keys = () => Array.from({ length: localStorage.length }, (_, i) => localStorage.key(i)!).sort()

describe('plugin UI state', () => {
  beforeEach(() => localStorage.clear())

  it('shows a toolbar until the person hides it, under its plugin and toolbar id', () => {
    expect(toolbarShown('com.example', 'main')).toBe(true)
    expect(keys()).toEqual([])
    setToolbarShown('com.example', 'main', false)
    expect(keys()).toEqual(['hew.pluginui.com.example/toolbar/main'])
    expect(toolbarShown('com.example', 'main')).toBe(false)
    expect(toolbarShown('com.example', 'other')).toBe(true)
    expect(toolbarShown('com.example.one', 'main')).toBe(true)
    setToolbarShown('com.example', 'main', true)
    expect(toolbarShown('com.example', 'main')).toBe(true)
  })

  it("removes one plugin's keys and no other's", () => {
    setToolbarShown('com.example', 'main', false)
    setToolbarShown('com.example.one', 'main', false)
    localStorage.setItem('hew.plugin.com.example/data', 'kept')
    removePluginUiState('com.example')
    expect(keys()).toEqual(['hew.plugin.com.example/data', 'hew.pluginui.com.example.one/toolbar/main'])
  })

  it('sweeps the keys of plugins that are not listed, and touches nothing else', () => {
    setToolbarShown('com.example', 'main', false)
    setToolbarShown('com.example.one', 'main', false)
    setToolbarShown('com.example.one', 'two', false)
    localStorage.setItem('hew.pluginui.com.gone/window/main', '{}')
    localStorage.setItem('hew.plugin.com.gone/data', 'kept')
    localStorage.setItem('hew.settings.theme', 'dark')
    sweepPluginUiState(new Set(['com.example']))
    expect(keys()).toEqual(['hew.plugin.com.gone/data', 'hew.pluginui.com.example/toolbar/main', 'hew.settings.theme'])
  })

  it('tells subscribers of a change made here, and of one another window made', () => {
    const changed = vi.fn()
    const stop = subscribePluginUiState(changed)
    setToolbarShown('com.example', 'main', false)
    expect(changed).toHaveBeenCalledTimes(1)
    window.dispatchEvent(new StorageEvent('storage', { key: 'hew.pluginui.com.example/toolbar/main' }))
    expect(changed).toHaveBeenCalledTimes(2)
    window.dispatchEvent(new StorageEvent('storage', { key: 'hew.settings.theme' }))
    expect(changed).toHaveBeenCalledTimes(2)
    stop()
    setToolbarShown('com.example', 'main', true)
    window.dispatchEvent(new StorageEvent('storage', { key: 'hew.pluginui.com.example/toolbar/main' }))
    expect(changed).toHaveBeenCalledTimes(2)
  })

  it('has its prefix among the storage rows of the plugins feature', () => {
    const registry = JSON.parse(readFileSync(join(ROOT, 'preview-features.json'), 'utf8')) as {
      features: { id: string; loader?: { storage: string[] } }[]
    }
    expect(registry.features.find((f) => f.id === 'plugins')!.loader!.storage).toContain('localStorage keys: hew.pluginui.')
  })
})
