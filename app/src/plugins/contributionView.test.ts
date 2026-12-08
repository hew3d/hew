/* oxlint-disable lingui/no-unlocalized-strings -- test data. */
/**
 * What a window draws of the plugins' contributions: menu roots, plugin
 * menus, dock verbs, toolbars, palette entries and Shop's items, from the
 * contributions store and the window's own state. Pure: no DOM, no host.
 */

import { describe, expect, it } from 'vitest'
import { uiSelectionJson } from '../api/viewMirror'
import type { SelItem } from '../panels/treeModel'
import type { ContributedPlugin, ContributionsSnapshot } from './contributionStore'
import {
  iconDataUrl,
  localText,
  parseItemId,
  pluginBadge,
  viewContributions,
  whenContextFrom,
  type ContributionsView,
  type ItemView,
  type MenuNodeView,
  type ViewEnv,
  type WhenAppState,
  type PluginLang,
} from './contributionView'
import type { PluginContributes } from './types'
import type { WhenContext } from './when'

const A = 'com.example.alpha'
const B = 'com.example.beta'
const TOOLS_TITLE = 'Available with plugin tools'

function plugin(id: string, contributes: PluginContributes, over: Partial<ContributedPlugin> = {}, name: unknown = id === A ? 'Alpha' : 'Beta'): ContributedPlugin {
  return {
    id,
    manifest: {
      id,
      name: name as string,
      version: '1.0.0',
      contributes: {
        commands: [
          { id: 'read', class: 'read_only', summary: 'Reads.' },
          { id: 'write', class: 'mutating', summary: 'Writes.' },
        ],
        ...contributes,
      },
    },
    state: 'enabled',
    blocked: null,
    icons: new Map(),
    ...over,
  }
}

const snapshot = (...plugins: ContributedPlugin[]): ContributionsSnapshot => ({
  plugins,
  names: new Map(plugins.map((p) => [p.id, p.manifest.name])),
})

/** A plugin's language with these tags in its chain and no catalogs. */
const lang = (...chain: string[]): PluginLang => ({ chain, lookup: () => null })

const ctx = (count = 0, platform: WhenContext['platform'] = 'web'): WhenContext => ({
  selection: { count, kind: count === 0 ? 'none' : 'object', kinds: count === 0 ? [] : ['object'] },
  context: { depth: 0, kind: 'root' },
  tool: { active: 'select' },
  document: { saved: true },
  platform,
})

const env = (over: Partial<ViewEnv> = {}): ViewEnv => ({
  when: ctx(),
  theme: 'light',
  toolbarShown: () => true,
  ...over,
})

const basic: PluginContributes = {
  actions: [
    { id: 'zulu', label: 'Zulu', command: 'read', description: 'Does zulu.' },
    { id: 'mike', label: 'Mike', command: 'write', when: 'selection.count == 1' },
    { id: 'window', label: 'Window', command: 'ui.open:main' },
    { id: 'tooly', label: 'Tooly', command: 'tool.activate:pick' },
    { id: 'toggly', label: 'Toggly', command: 'tool.toggle:pick' },
  ],
}

const items = (nodes: readonly MenuNodeView[]): ItemView[] =>
  nodes.flatMap((n) => (n.kind === 'item' ? [n] : n.kind === 'submenu' ? items(n.items) : []))

/** Every list of the view that draws items, flattened. */
const everyItem = (v: ContributionsView): ItemView[] => [
  ...Object.values(v.roots).flatMap(items),
  ...v.pluginMenus.flatMap((m) => items(m.items)),
  ...v.dockVerbs,
  ...v.toolbars.flatMap((t) => t.items),
  ...v.palette,
]

/** A node as one short word. */
const shape = (nodes: readonly MenuNodeView[]): unknown[] =>
  nodes.map((n) => (n.kind === 'separator' ? '-' : n.kind === 'submenu' ? { [n.label]: shape(n.items) } : n.id.replace('plugin:com.example.', '')))

describe('the view of contributions', () => {
  it('is empty for an empty store', () => {
    const v = viewContributions(snapshot(), env())
    expect(everyItem(v)).toEqual([])
    expect(v.pluginMenus).toEqual([])
    expect(v.toolbars).toEqual([])
    for (const list of Object.values(v.roots)) expect(list).toEqual([])
  })

  it('has every root a menu bar and Shop draw, and its own words', () => {
    const v = viewContributions(snapshot(), env())
    expect(Object.keys(v.roots).sort()).toEqual(
      ['camera', 'draw', 'edit', 'file', 'help', 'object', 'shop.document', 'shop.settings', 'tools', 'view', 'window'],
    )
    expect(v.words).toEqual({ toolbars: 'Toolbars', paletteGroup: 'Plugins' })
  })

  it('describes an item: its id, plugin and plugin name, label and description, with no shortcut', () => {
    const v = viewContributions(snapshot(plugin(A, { ...basic, menus: { edit: ['zulu'] } })), env())
    expect(v.roots.edit).toEqual([
      {
        kind: 'item',
        id: `plugin:${A}:zulu`,
        plugin: A,
        action: 'zulu',
        pluginName: 'Alpha',
        label: 'Zulu',
        description: 'Does zulu.',
        icon: null,
        enabled: true,
        title: null,
      },
    ])
  })

  it('orders by plugin id, then as the manifest lists, everywhere', () => {
    const of = (id: string) =>
      plugin(id, {
        ...basic,
        menus: { edit: ['zulu', '-', 'mike'], help: ['window'], dock: ['zulu', 'mike'], plugin: ['zulu'] },
        toolbars: [
          { id: 'z', label: 'Z', items: ['zulu', 'mike'] },
          { id: 'a', label: 'A', items: ['mike'] },
        ],
      })
    // The store orders the plugins; the view keeps that order.
    const v = viewContributions(snapshot(of(A), of(B)), env({ when: ctx(1) }))
    expect(shape(v.roots.edit)).toEqual(['alpha:zulu', '-', 'alpha:mike', 'beta:zulu', '-', 'beta:mike'])
    expect(shape(v.roots.help)).toEqual(['alpha:window', 'beta:window'])
    expect(v.pluginMenus.map((m) => [m.plugin, m.name])).toEqual([
      [A, 'Alpha'],
      [B, 'Beta'],
    ])
    expect(v.toolbars.map((t) => t.key)).toEqual([`${A}/z`, `${A}/a`, `${B}/z`, `${B}/a`])
    expect(shape(v.dockVerbs)).toEqual(['alpha:zulu', 'alpha:mike', 'beta:zulu', 'beta:mike'])
    // Every declared action that can run, in the manifest's order.
    expect(shape(v.palette)).toEqual(['alpha:zulu', 'alpha:mike', 'alpha:window', 'beta:zulu', 'beta:mike', 'beta:window'])
  })

  it('keeps separators and submenus, and leaves out an empty submenu and the separators it strands', () => {
    const v = viewContributions(
      snapshot(
        plugin(A, {
          ...basic,
          menus: {
            plugin: ['zulu', '-', { submenu: 'More', items: ['mike', '-', 'window'] }],
            edit: ['zulu', '-', { submenu: 'Nothing', items: [] }],
            view: [{ submenu: 'Nothing', items: [] }],
          },
        }),
        plugin(B, { ...basic, menus: { plugin: [] } }),
      ),
      env(),
    )
    expect(v.pluginMenus).toHaveLength(1)
    expect(shape(v.pluginMenus[0].items)).toEqual(['alpha:zulu', '-', { More: ['alpha:mike', '-', 'alpha:window'] }])
    expect(shape(v.roots.edit)).toEqual(['alpha:zulu'])
    expect(v.roots.view).toEqual([])
  })

  it('shows in the dock the dock root and then what only the context root adds, flat and each once', () => {
    const v = viewContributions(
      snapshot(
        plugin(A, {
          ...basic,
          menus: { dock: ['zulu', '-', { submenu: 'S', items: ['mike'] }], context: ['mike', 'window', 'zulu'] },
        }),
      ),
      env(),
    )
    expect(shape(v.dockVerbs)).toEqual(['alpha:zulu', 'alpha:mike', 'alpha:window'])
  })

  describe('enabled and shown', () => {
    const all: PluginContributes = {
      ...basic,
      menus: { edit: ['zulu', 'mike'], plugin: ['mike'], dock: ['mike'] },
      toolbars: [{ id: 'main', label: 'Main', items: ['mike'] }],
    }
    const view = (when: WhenContext, over: Partial<ContributedPlugin> = {}) => viewContributions(snapshot(plugin(A, all, over)), env({ when }))
    const mikes = (v: ContributionsView) => [
      ...items(v.roots.edit),
      ...items(v.pluginMenus[0].items),
      ...v.dockVerbs,
      ...v.toolbars[0].items,
    ].filter((i) => i.action === 'mike')

    it('greys an item whose `when` is false, with no title, and hides it from the palette', () => {
      const off = view(ctx(0))
      expect(mikes(off).map((i) => [i.enabled, i.title])).toEqual(Array(4).fill([false, null]))
      expect(off.palette.map((i) => i.action)).toEqual(['zulu', 'window'])
      const on = view(ctx(1))
      expect(mikes(on).map((i) => i.enabled)).toEqual(Array(4).fill(true))
      expect(on.palette.map((i) => i.action)).toEqual(['zulu', 'mike', 'window'])
    })

    it('greys an item whose `when` cannot be read, without throwing', () => {
      const v = viewContributions(
        snapshot(plugin(A, { actions: [{ id: 'bad', label: 'Bad', command: 'read', when: 'nonsense ==' }], menus: { edit: ['bad'] } })),
        env(),
      )
      expect(items(v.roots.edit)[0].enabled).toBe(false)
      expect(v.palette).toEqual([])
    })

    it('leaves the items of a plugin that is idle, starting or running enabled', () => {
      for (const state of ['enabled', 'activating', 'activated'] as const) {
        const v = view(ctx(1), { state })
        expect(mikes(v).map((i) => i.enabled), state).toEqual(Array(4).fill(true))
        expect(v.palette.length, state).toBe(3)
      }
    })

    it('shows the items of a crashed or blocked plugin disabled, titled with the state, and none in the palette', () => {
      const cases: [Partial<ContributedPlugin>, RegExp][] = [
        [{ state: 'crashed' }, /stopped/i],
        [{ state: 'blocked', blocked: 'needs_review' }, /blocked/i],
      ]
      for (const [over, title] of cases) {
        const v = view(ctx(1), over)
        const drawn = everyItem(v)
        expect(drawn).toHaveLength(5)
        for (const item of drawn) {
          expect(item.enabled).toBe(false)
          expect(item.title).toMatch(title)
        }
        expect(v.palette).toEqual([])
        // A toolbar with nothing to press still shows.
        expect(v.toolbars.map((t) => t.key)).toEqual([`${A}/main`])
        expect(v.pluginMenus).toHaveLength(1)
      }
    })

    it("shows a tool action disabled with its own label and icon, and a tool item with the tool's id, both titled", () => {
      const v = viewContributions(
        snapshot(
          plugin(
            A,
            {
              actions: [{ id: 'tooly', label: 'Tooly', command: 'tool.activate:pick', icon: 'i.svg' }, { id: 'toggly', label: 'Toggly', command: 'tool.toggle:pick' }],
              menus: { tools: ['tooly', 'toggly', 'tool:pick'] },
              toolbars: [{ id: 'main', label: 'Main', items: ['tool:pick', 'tooly'] }],
            },
            { icons: new Map([['i.svg', 'data:image/svg+xml;base64,aQ==']]) },
          ),
        ),
        env(),
      )
      expect(items(v.roots.tools).map((i) => [i.id, i.action, i.label, i.icon, i.enabled, i.title])).toEqual([
        [`plugin:${A}:tooly`, 'tooly', 'Tooly', 'data:image/svg+xml;base64,aQ==', false, TOOLS_TITLE],
        [`plugin:${A}:toggly`, 'toggly', 'Toggly', null, false, TOOLS_TITLE],
        [`plugin:${A}:tool:pick`, null, 'pick', null, false, TOOLS_TITLE],
      ])
      expect(v.toolbars[0].items.map((i) => i.label)).toEqual(['pick', 'Tooly'])
      expect(v.palette).toEqual([])
    })
  })

  it('names each toolbar, with its plugin and whether the person shows it', () => {
    const v = viewContributions(
      snapshot(plugin(A, { ...basic, toolbars: [{ id: 'one', label: 'One', items: ['zulu'] }, { id: 'two', label: 'Two', items: ['zulu'] }] })),
      env({ toolbarShown: (key) => key !== `${A}/two` }),
    )
    expect(v.toolbars.map(({ items: _, ...t }) => t)).toEqual([
      { key: `${A}/one`, plugin: A, id: 'one', pluginName: 'Alpha', label: 'One', shown: true },
      { key: `${A}/two`, plugin: A, id: 'two', pluginName: 'Alpha', label: 'Two', shown: false },
    ])
  })

  it('gives each icon as the data: URL read for the theme, and nothing else', () => {
    const p = plugin(
      A,
      {
        actions: [
          { id: 'one', label: 'One', command: 'read', icon: 'one.svg' },
          { id: 'two', label: 'Two', command: 'read', icon: { light: 'l.svg', dark: 'd.svg' } },
          { id: 'three', label: 'Three', command: 'read', icon: 'unread.svg' },
        ],
        menus: { edit: ['one', 'two', 'three'] },
      },
      { icons: new Map([['one.svg', 'data:one'], ['l.svg', 'data:light'], ['d.svg', 'data:dark']]) },
    )
    const icons = (theme: 'light' | 'dark') => items(viewContributions(snapshot(p), env({ theme })).roots.edit).map((i) => i.icon)
    expect(icons('light')).toEqual(['data:one', 'data:light', null])
    expect(icons('dark')).toEqual(['data:one', 'data:dark', null])
  })

  it('cleans and caps every text a plugin wrote', () => {
    const long = (n: number) => `‮${'x'.repeat(n)}`
    const v = viewContributions(
      snapshot(
        plugin(
          A,
          {
            actions: [{ id: 'one', label: `Ba\nd​ ${long(100)}`, description: long(400), command: 'read' }],
            menus: { plugin: ['one', { submenu: `Su‮b\t${long(100)}`, items: ['one'] }] },
            toolbars: [{ id: 'main', label: `To⁦ol\n${long(100)}`, items: ['one'] }],
          },
          {},
          `Na‮me\n${long(100)}`,
        ),
      ),
      env(),
    )
    const sub = v.pluginMenus[0].items[1] as Extract<MenuNodeView, { kind: 'submenu' }>
    const item = v.palette[0]
    const texts: [string, number, string][] = [
      [item.label, 64, 'Ba d x'],
      [item.description, 200, 'x'],
      [item.pluginName, 64, 'Name x'],
      [v.pluginMenus[0].name, 64, 'Name x'],
      [v.toolbars[0].label, 64, 'Tool x'],
      [v.toolbars[0].pluginName, 64, 'Name x'],
      [sub.label, 64, 'Sub x'],
    ]
    for (const [text, max, start] of texts) {
      expect(text.startsWith(start), text).toBe(true)
      expect([...text].length).toBeLessThanOrEqual(max)
      expect(text).not.toMatch(/[‮​⁦\n\t]/)
    }
  })

  it('picks the locale it was asked for in every text, and names a plugin that has no usable name by its id', () => {
    const text = (en: string) => ({ en, de: `${en}-de` })
    const p = plugin(
      A,
      {
        actions: [{ id: 'one', label: text('One'), description: text('Desc'), command: 'read' }],
        menus: { plugin: ['one', { submenu: text('Sub'), items: ['one'] }] },
        toolbars: [{ id: 'main', label: text('Bar'), items: ['one'] }],
      },
      {},
      text('Alpha'),
    )
    const v = viewContributions(snapshot({ ...p, lang: lang('de') }), env())
    expect([v.palette[0].label, v.palette[0].description, v.palette[0].pluginName, v.toolbars[0].label]).toEqual(['One-de', 'Desc-de', 'Alpha-de', 'Bar-de'])
    expect((v.pluginMenus[0].items[1] as { label: string }).label).toBe('Sub-de')
    const blank = viewContributions(snapshot(plugin(A, { ...basic, menus: { plugin: ['zulu'] } }, {}, '​')), env())
    expect(blank.pluginMenus[0].name).toBe(A)
  })

  describe('in Shop', () => {
    const shop: PluginContributes = {
      ...basic,
      menus: {
        'shop.document': ['window', '-', 'zulu', '-', 'mike', { submenu: 'Gone', items: ['window', 'mike'] }],
        'shop.settings': [{ submenu: 'Kept', items: ['mike', '-', 'zulu', '-', 'tooly'] }],
        edit: ['zulu'],
        plugin: ['zulu'],
        dock: ['zulu'],
      },
      toolbars: [{ id: 'main', label: 'Main', items: ['zulu'] }],
    }

    it('hides what opens a window or has a mutating command, with the separators that leaves', () => {
      // `mike` would be enabled by its `when`: it is hidden all the same.
      const v = viewContributions(snapshot(plugin(A, shop)), env({ when: ctx(1, 'shop') }))
      expect(shape(v.roots['shop.document'])).toEqual(['alpha:zulu'])
      expect(shape(v.roots['shop.settings'])).toEqual([{ Kept: ['alpha:zulu', '-', 'alpha:tooly'] }])
    })

    it('has no toolbars, dock verbs, plugin menus or palette entries', () => {
      const v = viewContributions(snapshot(plugin(A, shop)), env({ when: ctx(0, 'shop') }))
      expect(v.toolbars).toEqual([])
      expect(v.dockVerbs).toEqual([])
      expect(v.pluginMenus).toEqual([])
      expect(v.palette).toEqual([])
    })

    it('hides nothing of the kind elsewhere', () => {
      const v = viewContributions(snapshot(plugin(A, shop)), env({ when: ctx(1, 'desktop') }))
      expect(v.palette.map((i) => i.action)).toEqual(['zulu', 'mike', 'window'])
    })
  })

  describe('where plugin windows cannot open (the Windows desktop, CB-RULINGS R43)', () => {
    const windowed: PluginContributes = { ...basic, menus: { plugin: ['window', '-', 'zulu'] }, toolbars: [{ id: 'main', label: 'Main', items: ['window', 'zulu'] }] }

    it('hides the actions that open a window, as Shop does, and nothing else', () => {
      const v = viewContributions(snapshot(plugin(A, windowed)), env({ when: ctx(1, 'desktop'), noWindows: true }))
      expect(v.palette.map((i) => i.action)).toEqual(['zulu', 'mike'])
      expect(shape(v.pluginMenus[0].items)).toEqual(['alpha:zulu'])
      expect(v.toolbars[0].items.map((i) => i.action)).toEqual(['zulu'])
    })

    it('shows them when windows can open', () => {
      const v = viewContributions(snapshot(plugin(A, windowed)), env({ when: ctx(1, 'desktop'), noWindows: false }))
      expect(v.palette.map((i) => i.action)).toEqual(['zulu', 'mike', 'window'])
    })
  })
})

describe('choosing the text to show', () => {
  it("takes the language's exact tag, else `en`, else the first key by code point", () => {
    expect(localText('Plain', lang('fr'), '')).toBe('Plain')
    expect(localText({ de: 'A', fr: 'B' }, lang('fr'), '')).toBe('B')
    expect(localText({ fr: 'B', de: 'A' }, lang('ja'), '')).toBe('A')
    expect(localText({ en: 'A', ja: 'B' }, lang('ja'), '')).toBe('B')
    expect(localText({ ja: 'B', en: 'A' }, lang('pt-BR'), '')).toBe('A')
    expect(localText({ pt: 'P', en: 'E' }, lang('pt-BR'), '')).toBe('E')
    expect(localText({ a: 'x', B: 'y' }, lang('ja'), '')).toBe('y')
  })

  it('reads only the keys a manifest wrote', () => {
    expect(localText({ de: 'A' }, lang('constructor'), '')).toBe('A')
    expect(localText({ de: 'A' }, lang('toString'), '')).toBe('A')
  })
})

describe('the origin badge of a history entry', () => {
  const names = new Map([[A, { en: 'Al‮pha', de: 'Alfa' }]])
  const snapIn = (tag: string): ContributionsSnapshot => ({ plugins: [], names, langs: new Map([[A, lang(tag)]]) })
  const snap = snapIn('en')

  it("names an installed plugin, enabled or not, in the plugin's language", () => {
    expect(pluginBadge(snapIn('en'), `plugin:${A}`)?.text).toBe('Alpha')
    expect(pluginBadge(snapIn('de'), `plugin:${A}`)?.text).toBe('Alfa')
    expect(pluginBadge(snap, `plugin:${A}`)?.title).toContain(A)
  })

  it('uses the id of one no longer installed', () => {
    expect(pluginBadge(snap, 'plugin:com.example.gone')?.text).toBe('com.example.gone')
  })

  it('leaves every other origin alone', () => {
    for (const origin of ['live:3', 'plugin', 'plugin:', 'app', '']) expect(pluginBadge(snap, origin), origin).toBeNull()
  })
})

describe('an item id', () => {
  it('names a plugin and an action', () => {
    expect(parseItemId(`plugin:${A}:mark-it`)).toEqual({ plugin: A, action: 'mark-it' })
  })

  it('is nothing else', () => {
    for (const id of [`plugin:${A}:tool:pick`, `plugin:${A}`, `plugin:${A}:`, 'plugin::x', `plugin-toolbar:${A}/main`, 'edit-group', `x plugin:${A}:a`]) {
      expect(parseItemId(id), id).toBeNull()
    }
  })
})

describe('an icon', () => {
  it('becomes a data: URL of an SVG image, whatever bytes it holds', () => {
    const bytes = new TextEncoder().encode('<?xml version="1.0"?><svg><title>é</title></svg>')
    const url = iconDataUrl(bytes.buffer as ArrayBuffer)!
    expect(url.startsWith('data:image/svg+xml;base64,')).toBe(true)
    expect(Uint8Array.from(atob(url.slice(url.indexOf(',') + 1)), (c) => c.charCodeAt(0))).toEqual(bytes)
  })

  it('is refused over 64 KiB', () => {
    expect(iconDataUrl(new ArrayBuffer(64 * 1024))).not.toBeNull()
    expect(iconDataUrl(new ArrayBuffer(64 * 1024 + 1))).toBeNull()
  })
})

describe("the `when` context of a window's state", () => {
  const state = (over: Partial<WhenAppState> = {}): WhenAppState => ({
    platform: 'desktop',
    selectionMirror: '[]',
    sessionStack: [],
    inContext: [],
    activeTool: 'rectangle',
    documentSaved: false,
    ...over,
  })

  it('carries the tool, the saved flag and the platform, at the root with nothing selected', () => {
    expect(whenContextFrom(state())).toEqual({
      selection: { count: 0, kind: 'none', kinds: [] },
      context: { depth: 0, kind: 'root' },
      tool: { active: 'rectangle' },
      document: { saved: false },
      platform: 'desktop',
    })
  })

  it('counts what the selection mirror holds: drafting selections are not there', () => {
    const selection = [
      { kind: 'object', id: 3n },
      { kind: 'draft-edge', id: 4n },
    ] as unknown as SelItem[]
    expect(whenContextFrom(state({ selectionMirror: uiSelectionJson(selection) })).selection).toEqual({ count: 1, kind: 'object', kinds: ['object'] })
    expect(whenContextFrom(state({ selectionMirror: uiSelectionJson(selection.slice(1)) })).selection).toEqual({ count: 0, kind: 'none', kinds: [] })
  })

  it('counts session frames and in-context entries in the depth, and takes the kind of the innermost', () => {
    const group = { kind: 'group', id: '1' }
    const instance = { kind: 'instance', id: '2' }
    const object = { kind: 'object', id: '3' }
    expect(whenContextFrom(state({ sessionStack: [group, instance] })).context).toEqual({ depth: 2, kind: 'instance' })
    expect(whenContextFrom(state({ sessionStack: [group], inContext: [object] })).context).toEqual({ depth: 2, kind: 'object' })
    expect(whenContextFrom(state({ inContext: [instance] })).context).toEqual({ depth: 1, kind: 'instance' })
  })

  it("leaves out the innermost session frame's own node, and no other", () => {
    const sel = (...e: { kind: string; id: string }[]) => JSON.stringify(e)
    const outer = { kind: 'group', id: '1' }
    const inner = { kind: 'group', id: '2' }
    expect(whenContextFrom(state({ sessionStack: [outer, inner], selectionMirror: sel(inner) })).selection.count).toBe(0)
    expect(whenContextFrom(state({ sessionStack: [outer, inner], selectionMirror: sel(outer, { kind: 'object', id: '2' }) })).selection.count).toBe(2)
    // An in-context entry selects its target.
    const target = { kind: 'object', id: '9' }
    expect(whenContextFrom(state({ inContext: [target], selectionMirror: sel(target) })).selection.count).toBe(1)
    expect(whenContextFrom(state({ sessionStack: [inner], inContext: [target], selectionMirror: sel(inner, target) })).selection.count).toBe(1)
  })

  it('has no selection in Shop, whatever it is given', () => {
    const shop = whenContextFrom(state({ platform: 'shop', selectionMirror: '[{"kind":"object","id":"1"}]', activeTool: 'tape' }))
    expect(shop.selection).toEqual({ count: 0, kind: 'none', kinds: [] })
    expect(shop.context).toEqual({ depth: 0, kind: 'root' })
    expect(shop.tool.active).toBe('tape')
    expect(shop.platform).toBe('shop')
  })

  it('reads a mirror it cannot understand as nothing selected', () => {
    for (const bad of ['', 'null', '{}', 'nonsense', '[1]']) {
      expect(whenContextFrom(state({ selectionMirror: bad })).selection.count, bad).toBe(0)
    }
  })
})
