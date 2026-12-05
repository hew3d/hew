/**
 * The wall at plugin menus and toolbars: the behavior id that gates them,
 * where it is read, and that the shared components which draw them take
 * their words as props and hold none of their own.
 */

import { readFileSync } from 'node:fs'
import { dirname, join, resolve } from 'node:path'
import { fileURLToPath } from 'node:url'
import { describe, expect, it, vi } from 'vitest'
import type { PreviewFeature } from './registry'
import { createWall } from './wall'

const SRC = resolve(dirname(fileURLToPath(import.meta.url)), '..')
const ROOT = resolve(SRC, '../..')
const FEATURES = (JSON.parse(readFileSync(join(ROOT, 'preview-features.json'), 'utf8')) as { features: PreviewFeature[] }).features
const read = (file: string) => readFileSync(join(SRC, file), 'utf8')
const READ = /\bbehaviorEnabled\(\s*'plugin-contributions'\s*\)/

describe('the plugin-contributions behavior', () => {
  it('is registered on the plugins feature', () => {
    expect(FEATURES.find((f) => f.id === 'plugins')?.behaviors).toContain('plugin-contributions')
  })

  it('is read literally where the editor window takes the contributions', () => {
    expect(read('App.tsx')).toMatch(READ)
  })

  it('is read literally where Shop Mode takes them', () => {
    expect([read('shop/ShopApp.tsx'), read('shop/usePluginHost.ts')].some((text) => READ.test(text))).toBe(true)
  })

  it('is off in a production build, and with the Plugins switch off', () => {
    const none = { off: new Set<string>(), on: new Set<string>() }
    const on = { off: new Set<string>(), on: new Set(['plugins']) }
    expect(createWall(false, FEATURES, on).behaviorEnabled('plugin-contributions')).toBe(false)
    expect(createWall(true, FEATURES, none).behaviorEnabled('plugin-contributions')).toBe(false)
    expect(createWall(true, FEATURES, on).behaviorEnabled('plugin-contributions')).toBe(true)
  })

  it('does not gate the host itself', () => {
    expect(read('plugins/host.ts')).not.toMatch(READ)
  })
})

describe('shared components that draw contributed items', () => {
  const SHARED = [
    'panels/MenuBar.tsx',
    'panels/ToolRail.tsx',
    'panels/ContextualDock.tsx',
    'panels/dockLogic.ts',
    'panels/ChangesPanel.tsx',
    'palette/CommandPalette.tsx',
    'palette/registry.ts',
    'shop/DocumentMenu.tsx',
    'shop/SettingsMenu.tsx',
    'shop/MenuPanel.tsx',
  ]

  it.each(SHARED)('%s holds no plugin words and imports nothing of plugins', (file) => {
    const text = read(file)
    expect(text).not.toMatch(/plugin/i)
  })

  it('takes the toolbar list heading as a prop', () => {
    expect(read('panels/MenuBar.tsx')).not.toMatch(/t`Toolbars`|msg`Toolbars`|['">]Toolbars['"<]/)
  })

  it('has no words for contributed items in a production build', async () => {
    vi.resetModules()
    vi.doMock('./build', () => ({ previewBuild: false }))
    const { paletteEntries } = await import('../palette/registry')
    expect(paletteEntries().filter((e) => (e.group as string) === 'Extra')).toEqual([])
    vi.doUnmock('./build')
    vi.resetModules()
  }, 60_000)
})
