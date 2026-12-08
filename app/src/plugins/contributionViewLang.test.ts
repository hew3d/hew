/* oxlint-disable lingui/no-unlocalized-strings -- test data. */
/**
 * Catalog keys in what a window draws (M5 D34, D35): `viewContributions`,
 * `pluginName` and `pluginBadge` resolve a `{ "$t": key }` through the
 * plugin's own `PluginLang`, and name the fallback of each site when no
 * catalog in the chain holds the key.
 *
 * The seam these tests fix: a `ContributedPlugin` carries `lang:
 * PluginLang`, and a snapshot carries `langs`, one per installed plugin
 * (what `pluginBadge` names a disabled plugin by). `ViewEnv` no longer
 * holds a `locale` string. `pluginBadge(snapshot, connection)` takes no
 * locale.
 */

import { describe, expect, it } from 'vitest'
import type { ContributedPlugin, ContributionsSnapshot } from './contributionStore'
import { pluginBadge, pluginName, viewContributions, type PluginLang, type ViewEnv } from './contributionView'
import type { LocalizableString, PluginContributes } from './types'
import type { WhenContext } from './when'

const A = 'com.example.alpha'
const B = 'com.example.beta'

const langOf = (chain: string[], messages: Record<string, string> = {}): PluginLang => ({
  chain,
  lookup: (key) => (Object.hasOwn(messages, key) ? messages[key] : null),
})
const key = (k: string): LocalizableString => ({ $t: k })

function plugin(id: string, contributes: PluginContributes, lang: PluginLang, name: LocalizableString = key('name')): ContributedPlugin & { lang: PluginLang } {
  return {
    id,
    manifest: {
      id,
      name,
      version: '1.0.0',
      contributes: { commands: [{ id: 'read', class: 'read_only', summary: 'Reads.' }], ...contributes },
    },
    state: 'enabled',
    blocked: null,
    icons: new Map(),
    lang,
  }
}

const snapshot = (...plugins: (ContributedPlugin & { lang: PluginLang })[]): ContributionsSnapshot & { langs: ReadonlyMap<string, PluginLang> } => ({
  plugins,
  names: new Map(plugins.map((p) => [p.id, p.manifest.name])),
  langs: new Map(plugins.map((p) => [p.id, p.lang])),
})

const when: WhenContext = {
  selection: { count: 0, kind: 'none', kinds: [] },
  context: { depth: 0, kind: 'root' },
  tool: { active: 'select' },
  document: { saved: true },
  platform: 'web',
}
const env = (): ViewEnv => ({ when, theme: 'light', toolbarShown: () => true }) as ViewEnv

const GERMAN = langOf(['de', 'en'], {
  name: 'Teile-Etiketten',
  'action.run': 'Starten',
  'action.run.description': 'Startet es.',
  'toolbar.main': 'Leiste',
  'menu.more': 'Mehr',
})

const contributes: PluginContributes = {
  actions: [{ id: 'run', label: key('action.run'), description: key('action.run.description'), command: 'read' }],
  menus: { plugin: ['run', { submenu: key('menu.more'), items: ['run'] }] },
  toolbars: [{ id: 'main', label: key('toolbar.main'), items: ['run'] }],
}

describe('keys in the view of contributions (D34, D35)', () => {
  it('resolves every text of a plugin from its own chain', () => {
    const v = viewContributions(snapshot(plugin(A, contributes, GERMAN)), env())
    expect([v.palette[0].label, v.palette[0].description, v.palette[0].pluginName, v.toolbars[0].label]).toEqual(['Starten', 'Startet es.', 'Teile-Etiketten', 'Leiste'])
    expect((v.pluginMenus[0].items[1] as { label: string }).label).toBe('Mehr')
    expect(v.pluginMenus[0].name).toBe('Teile-Etiketten')
  })

  it('gives each plugin its own language', () => {
    const english = langOf(['en'], { name: 'Part Labels', 'action.run': 'Run', 'action.run.description': 'Runs it.', 'toolbar.main': 'Bar', 'menu.more': 'More' })
    const v = viewContributions(snapshot(plugin(A, contributes, GERMAN), plugin(B, contributes, english)), env())
    expect(v.palette.map((i) => [i.plugin, i.label])).toEqual([
      [A, 'Starten'],
      [B, 'Run'],
    ])
  })

  it('falls back to the action id for a label, the toolbar id for a toolbar, the plugin id for a name', () => {
    const none = langOf([])
    const v = viewContributions(snapshot(plugin(A, contributes, none)), env())
    expect(v.palette[0].label).toBe('run')
    expect(v.palette[0].pluginName).toBe(A)
    expect(v.toolbars[0].label).toBe('main')
    expect(v.pluginMenus[0].name).toBe(A)
  })

  it('falls back to the empty string for a description', () => {
    const v = viewContributions(snapshot(plugin(A, contributes, langOf([]))), env())
    expect(v.palette[0].description).toBe('')
  })

  it('names a submenu with no text by the plugin, as a plain empty label does', () => {
    const v = viewContributions(snapshot(plugin(A, contributes, langOf(['en'], { name: 'Part Labels' }))), env())
    expect((v.pluginMenus[0].items[1] as { label: string }).label).toBe('Part Labels')
  })

  it('cleans and caps what a catalog says, as it does a manifest string', () => {
    const lang = langOf(['en'], { 'action.run': 'Ru‮n\n' + 'x'.repeat(100), name: '​' })
    const v = viewContributions(snapshot(plugin(A, contributes, lang)), env())
    expect(v.palette[0].label).not.toMatch(/[‮\n]/)
    expect([...v.palette[0].label].length).toBeLessThanOrEqual(64)
    expect(v.palette[0].pluginName).toBe(A)
  })

  it('still reads a plain string and a by-locale map', () => {
    const plain: PluginContributes = { actions: [{ id: 'run', label: { en: 'Run', de: 'Los' }, description: 'Plain.', command: 'read' }] }
    const v = viewContributions(snapshot(plugin(A, plain, langOf(['de', 'en']), 'Alpha')), env())
    expect([v.palette[0].label, v.palette[0].description, v.palette[0].pluginName]).toEqual(['Los', 'Plain.', 'Alpha'])
  })
})

describe('keys in a plugin name and a history badge (D34, D35)', () => {
  it('names a plugin by its chain, else by its id', () => {
    expect(pluginName(A, key('name'), GERMAN)).toBe('Teile-Etiketten')
    expect(pluginName(A, key('missing'), GERMAN)).toBe(A)
    expect(pluginName(A, undefined, GERMAN)).toBe(A)
    expect(pluginName(A, 'Alpha', langOf([]))).toBe('Alpha')
  })

  it("names an installed plugin, enabled or not, in the plugin's own language", () => {
    const snap = snapshot(plugin(A, {}, GERMAN))
    expect(pluginBadge(snap, `plugin:${A}`)?.text).toBe('Teile-Etiketten')
    const disabled: ContributionsSnapshot & { langs: ReadonlyMap<string, PluginLang> } = { plugins: [], names: snap.names, langs: snap.langs }
    expect(pluginBadge(disabled, `plugin:${A}`)?.text).toBe('Teile-Etiketten')
  })

  it('uses the id of a plugin with no language on record', () => {
    const snap: ContributionsSnapshot & { langs: ReadonlyMap<string, PluginLang> } = { plugins: [], names: new Map([[A, key('name')]]), langs: new Map() }
    expect(pluginBadge(snap, `plugin:${A}`)?.text).toBe(A)
  })
})
