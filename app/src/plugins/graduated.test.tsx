/**
 * Plugins are part of a production build (GRADUATION-PLAN D43, D48): no
 * registry entry, no gate left in the app, no per-person switch, and the
 * realm probe behind a build flag of its own.
 */
import { cleanup, fireEvent, render, renderHook, screen, waitFor } from '@testing-library/react'
import { readFileSync, readdirSync, statSync } from 'node:fs'
import { dirname, join, resolve, sep } from 'node:path'
import { fileURLToPath } from 'node:url'
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest'

const { startHost } = vi.hoisted(() => ({ startHost: vi.fn(() => () => {}) }))

// As a production build sees the wall.
vi.mock('../preview/build', () => ({ previewBuild: false }))
vi.mock('./host', async (importOriginal) => ({
  ...(await importOriginal<typeof import('./host')>()),
  startPluginHost: startHost,
}))
vi.mock('./PluginsSettingsPage', () => ({ PluginsSettingsPage: () => <div data-testid="plugins-settings" /> }))
vi.mock('../api/eventPump', () => ({ pumpEvents: vi.fn() }))

const SRC = resolve(dirname(fileURLToPath(import.meta.url)), '..').split(sep).join('/')
const ROOT = resolve(SRC, '../..')

const sources = (dir: string): string[] =>
  readdirSync(dir).flatMap((n) => {
    const p = `${dir}/${n}`
    if (statSync(p).isDirectory()) return n === 'wasm' || n === 'locales' || n === 'test' ? [] : sources(p)
    return /\.tsx?$/.test(n) && !/\.test\.tsx?$/.test(n) ? [p] : []
  })

beforeEach(() => {
  vi.resetModules()
  localStorage.clear()
  startHost.mockClear()
})
afterEach(() => {
  cleanup()
  localStorage.clear()
})

describe('the registry', () => {
  it('has no plugins entry, and no feature that loads code', () => {
    const { features } = JSON.parse(readFileSync(join(ROOT, 'preview-features.json'), 'utf8')) as {
      features: { id: string; loader?: unknown }[]
    }
    expect(features.map((f) => f.id)).not.toContain('plugins')
    expect(features.filter((f) => f.loader !== undefined)).toEqual([])
  })
})

describe('a production build', () => {
  it('has a Plugins tab in Settings', async () => {
    const { SettingsWindow } = await import('../settings/SettingsWindow')
    render(<SettingsWindow />)
    fireEvent.click(screen.getByRole('tab', { name: 'Plugins' }))
    expect(await screen.findByTestId('plugins-settings')).toBeTruthy()
    expect(screen.queryByRole('tab', { name: 'Preview' })).toBeNull()
  })

  it('has the Plugins section on the in-page Settings', async () => {
    // The real section, so it is its own marker that is found.
    vi.doUnmock('./PluginsSettingsPage')
    const { SettingsPage } = await import('../settings/page/SettingsPage')
    const noop = () => {}
    render(<SettingsPage onClose={noop} actions={{ openLibrary: noop, managePlugins: noop, reportBug: noop, sentReports: noop, openHelp: noop }} />)
    fireEvent.click(document.getElementById('settings-nav-plugins')!)
    await waitFor(() => expect(document.querySelector('[data-plugins-settings]')).not.toBeNull(), { timeout: 15_000 })
  })

  it('lists the Plugins command in the palette', async () => {
    const { CommandPalette } = await import('../palette/CommandPalette')
    render(<CommandPalette open onClose={() => {}} onRun={() => {}} />)
    expect(screen.getByText('Manage installed plugins and get new ones')).toBeTruthy()
  })

  // A preview user who had switched Plugins off keeps that stored value;
  // nothing reads it (D48).
  it.each([
    ['nothing stored', null],
    ['the old switch stored off', JSON.stringify({ off: ['plugins'], on: [] })],
  ])('starts the Shop plugin host with %s', async (_name, stored) => {
    if (stored !== null) localStorage.setItem('hew.settings.preview', stored)
    const { useShopPluginHost } = await import('../shop/usePluginHost')
    const scene = { note_document_event: vi.fn() } as never
    renderHook(() =>
      useShopPluginHost({ scene, bridge: {} as never, toast: () => undefined, title: () => 'T', harness: () => null }),
    )
    await waitFor(() => expect(startHost).toHaveBeenCalledTimes(1))
  })

  it('has every plugin root', async () => {
    const roots = (await import('./loaderRoots')) as unknown as Record<string, unknown>
    for (const name of [
      'PluginsSettingsPage',
      'pluginsSide',
      'useUpdateCount',
      'UpdateDot',
      'shopPluginManager',
      'PluginWindowLayer',
      'loadNativeMenuPush',
      'loadPluginHost',
    ]) {
      expect(roots[name], name).toBeTruthy()
    }
  })
})

describe('no gate is left in the app', () => {
  it.each([
    ["the plugins loader, pane and switch", /(loaderEnabled|paneAllowed|featureEnabled)\(\s*'plugins'\s*\)/],
    ['the plugin behaviors', /behaviorEnabled\(\s*'plugin-(forward|contributions)'\s*\)/],
    ['the probe root through the wall', /rootAllowed\(\s*'plugin-probe'\s*\)/],
    ['the switch hook', /usePluginsSwitch/],
  ])('asks nothing about %s', (_name, pattern) => {
    const files = sources(SRC)
    expect(files.length).toBeGreaterThan(100)
    expect(files.filter((f) => pattern.test(readFileSync(f, 'utf8'))).map((f) => f.slice(SRC.length + 1))).toEqual([])
  })
})

describe('the realm probe root', () => {
  it('is selected by the probe build flag and the hash, not by the wall', () => {
    const main = readFileSync(join(SRC, 'main.tsx'), 'utf8')
    expect(main).toMatch(/__HEW_PROBE__\s*&&\s*window\.location\.hash\.startsWith\('#plugin-probe'\)/)
  })

  it('is imported only behind the probe flag, in the importing module', () => {
    const importers = sources(SRC).filter(
      (f) => !f.includes('/plugins/probe/') && /import\(\s*['"`][^'"`]*ProbeRoot[^'"`]*['"`]\s*\)/.test(readFileSync(f, 'utf8')),
    )
    expect(importers).toHaveLength(1)
    expect(readFileSync(importers[0], 'utf8')).toMatch(/__HEW_PROBE__\s*\?\s*lazy\(\(\) => import\([^)]*ProbeRoot/)
    const statics = sources(SRC).filter(
      (f) => !f.includes('/plugins/probe/') && /^import (?!type )[^\n]*probe\/ProbeRoot/m.test(readFileSync(f, 'utf8')),
    )
    expect(statics).toEqual([])
  })
})
