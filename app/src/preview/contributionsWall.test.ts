/**
 * Plugin menus and toolbars: nothing gates them, and the shared components
 * which draw them take their words as props and hold none of their own.
 */

import { readFileSync } from 'node:fs'
import { dirname, join, resolve } from 'node:path'
import { fileURLToPath } from 'node:url'
import { describe, expect, it, vi } from 'vitest'
import type { PreviewFeature } from './registry'

const SRC = resolve(dirname(fileURLToPath(import.meta.url)), '..')
const ROOT = resolve(SRC, '../..')
const FEATURES = (JSON.parse(readFileSync(join(ROOT, 'preview-features.json'), 'utf8')) as { features: PreviewFeature[] }).features
const read = (file: string) => readFileSync(join(SRC, file), 'utf8')

describe('plugin contributions', () => {
  it('are taken in every build: the registry gates no behavior of theirs', () => {
    expect(FEATURES.flatMap((f) => f.behaviors).filter((b) => b.startsWith('plugin-'))).toEqual([])
    for (const file of ['App.tsx', 'shop/ShopApp.tsx', 'shop/usePluginHost.ts', 'plugins/host.ts']) {
      expect(read(file), file).not.toMatch(/behaviorEnabled\(\s*'plugin-/)
    }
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
