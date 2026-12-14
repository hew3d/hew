// @vitest-environment jsdom
/* oxlint-disable lingui/no-unlocalized-strings -- test data. */
/**
 * Plugin items while a plugin command holds the document
 * (docs/design/lost-actions.md D10, D15). The view takes the reason the
 * window shows (`ViewEnv.busyReason`; absent when free): every item is then
 * disabled and carries it as `blockedReason`.
 */
import { afterEach, describe, expect, it, vi } from 'vitest'
import { extraItemFrom, extraTip } from '../panels/extraItems'
import type { ContributedPlugin, ContributionsSnapshot } from './contributionStore'
import { createContributionStore } from './contributionStore'
import { viewContributions, type ContributionsView, type ItemView, type MenuNodeView, type ViewEnv, type WhenAppState } from './contributionView'
import { nativeMenuSpec, startNativeMenuPush, type NativeMenuNode, type NativeMenuSpec } from './nativeMenuPush'
import { createPluginUi } from './pluginUi'
import type { PluginContributes } from './types'
import type { WhenContext } from './when'

const REASON = 'Waiting for Cut List to finish'
const A = 'com.example.alpha'
const B = 'com.example.beta'
const C = 'com.example.gamma'

const ACTIONS = ['read', 'write', 'never', 'window', 'tooly']
const ROOTS = ['file', 'edit', 'object', 'view', 'draw', 'tools', 'camera', 'window', 'help', 'shop.document', 'shop.settings']

const contributes: PluginContributes = {
  commands: [
    { id: 'read', class: 'read_only', summary: 'Reads.' },
    { id: 'write', class: 'mutating', summary: 'Writes.' },
  ] as never,
  actions: [
    { id: 'read', label: 'Read', command: 'read' },
    { id: 'write', label: 'Write', command: 'write' },
    { id: 'never', label: 'Never', command: 'read', when: 'selection.count == 7' },
    { id: 'window', label: 'Window', command: 'ui.open:main' },
    { id: 'tooly', label: 'Tooly', command: 'tool.activate:pick' },
  ],
  menus: {
    ...Object.fromEntries(ROOTS.map((r) => [r, ACTIONS])),
    plugin: ['read', { submenu: 'More', items: [...ACTIONS, 'tool:pick'] }],
    dock: ACTIONS,
  } as never,
  toolbars: [{ id: 'main', label: 'Bar', items: ACTIONS }],
}

const plugin = (id: string, state: ContributedPlugin['state'] = 'enabled'): ContributedPlugin => ({
  id,
  manifest: { id, name: id.split('.').pop() as string, version: '1.0.0', contributes },
  state,
  blocked: null,
  icons: new Map(),
})

const plugins = [plugin(A), plugin(B, 'crashed'), plugin(C, 'blocked')]
const snapshot: ContributionsSnapshot = { plugins, names: new Map(plugins.map((p) => [p.id, p.manifest.name])) }

const when = (platform: WhenContext['platform']): WhenContext => ({
  selection: { count: 0, kind: 'none', kinds: [] },
  context: { depth: 0, kind: 'root' },
  tool: { active: 'select' },
  document: { saved: true },
  platform,
})

const env = (busyReason?: string, platform: WhenContext['platform'] = 'web'): ViewEnv => ({
  when: when(platform),
  theme: 'light',
  toolbarShown: () => true,
  ...(busyReason === undefined ? {} : { busyReason }),
})

const items = (nodes: readonly MenuNodeView[]): ItemView[] =>
  nodes.flatMap((n) => (n.kind === 'item' ? [n] : n.kind === 'submenu' ? items(n.items) : []))

/** Every list of the view that draws items, by name. */
const lists = (v: ContributionsView): [string, ItemView[]][] => [
  ...Object.entries(v.roots).map(([r, nodes]): [string, ItemView[]] => [`root ${r}`, items(nodes)]),
  ...v.pluginMenus.map((m): [string, ItemView[]] => [`menu ${m.plugin}`, items(m.items)]),
  ['dock', v.dockVerbs],
  ...v.toolbars.map((t): [string, ItemView[]] => [`toolbar ${t.key}`, t.items]),
  ['palette', v.palette],
]

const everyItem = (v: ContributionsView) => lists(v).flatMap(([, l]) => l)

const appState: WhenAppState = { platform: 'web', selectionMirror: '[]', sessionStack: [], inContext: [], activeTool: 'select', documentSaved: true }

describe('the view of contributions while the document is held (D15)', () => {
  const free = viewContributions(snapshot, env())
  const held = () => viewContributions(snapshot, env(REASON))

  it('carries no blocked reason while free', () => {
    expect(everyItem(free).filter((i) => i.blockedReason !== undefined)).toEqual([])
    expect(everyItem(free).some((i) => i.enabled)).toBe(true)
  })

  it('keeps every item in place, window items included, and disables each with the reason', () => {
    const v = held()
    expect(lists(v).map(([n, l]) => [n, l.map((i) => i.id)])).toEqual(lists(free).map(([n, l]) => [n, l.map((i) => i.id)]))
    const wrong = everyItem(v).filter((i) => i.enabled || i.blockedReason !== REASON)
    expect(wrong.map((i) => i.id)).toEqual([])
    expect(items(v.roots.edit).map((i) => i.action)).toContain('window')
  })

  it('keeps in the palette what busy disabled, and still leaves out what is off for another reason', () => {
    const ids = held().palette.map((i) => i.id)
    expect(ids).toEqual(free.palette.map((i) => i.id))
    expect(ids).toContain(`plugin:${A}:window`)
    expect(ids).not.toContain(`plugin:${A}:never`)
    expect(ids.filter((id) => id.startsWith(`plugin:${B}:`))).toEqual([])
  })

  it('changes nothing else: labels, notes, toolbars and their switches', () => {
    const bare = (v: ContributionsView) =>
      JSON.parse(JSON.stringify(v, (k, value) => (k === 'enabled' || k === 'blockedReason' || k === 'title' ? undefined : value))) as unknown
    expect(bare(held())).toEqual(bare(free))
  })

  it('shows the reason in place of the plugin title in a drawn item', () => {
    for (const item of everyItem(held())) {
      const drawn = extraItemFrom(item)
      expect(drawn.enabled, item.id).toBe(false)
      expect(drawn.title, item.id).toBe(REASON)
      expect(extraTip(drawn), item.id).toContain(REASON)
    }
    const tool = items(free.roots.edit).find((i) => i.id === `plugin:${A}:tooly`) as ItemView
    expect(extraItemFrom(tool).title).toBe('Available with plugin tools')
  })

  it('disables Shop items too', () => {
    const v = viewContributions(snapshot, env(REASON, 'shop'))
    const shop = [...items(v.roots['shop.document']), ...items(v.roots['shop.settings'])]
    expect(shop.length).toBeGreaterThan(0)
    expect(shop.filter((i) => i.enabled || i.blockedReason !== REASON)).toEqual([])
  })

  it('disables every native menu item, with no field the shell does not read', () => {
    const spec = nativeMenuSpec(held())
    const walk = (nodes: readonly NativeMenuNode[]): Extract<NativeMenuNode, { kind: 'item' }>[] =>
      nodes.flatMap((n) => (n.kind === 'item' ? [n] : n.kind === 'submenu' ? walk(n.items) : []))
    const found = [...Object.values(spec.roots).flatMap(walk), ...spec.pluginMenus.flatMap((m) => walk(m.items))]
    expect(found.map((n) => n.id)).toContain(`plugin:${A}:window`)
    expect(found.filter((n) => n.enabled)).toEqual([])
    for (const n of found) expect(Object.keys(n).sort()).toEqual(['enabled', 'id', 'kind', 'label', 'pluginName'])
  })
})

describe('a window gives the view its busy reason', () => {
  afterEach(() => localStorage.clear())

  function ui() {
    const store = createContributionStore()
    store.publish(snapshot)
    return createPluginUi({ store, host: { runAction: vi.fn(async () => 'ran' as const) } })
  }

  it('through PluginUi.view', () => {
    const made = ui()
    const held = made.view({ app: appState, theme: 'light', busyReason: REASON })
    expect(everyItem(held).filter((i) => i.enabled)).toEqual([])
    expect(everyItem(made.view({ app: appState, theme: 'light' })).some((i) => i.enabled)).toBe(true)
  })

  it('through the native menu push', async () => {
    const sent: NativeMenuSpec[] = []
    let busyReason: string | undefined
    const push = startNativeMenuPush({
      platform: { isTauri: true, isMac: true },
      ui: ui(),
      input: () => ({ app: appState, theme: 'light', busyReason }),
      onFocus: () => () => {},
      invoke: async (_c, { spec }) => void sent.push(spec),
    })
    await Promise.resolve()
    busyReason = REASON
    push.refresh()
    await Promise.resolve()
    expect(JSON.stringify(sent[0])).toContain('"enabled":true')
    expect(JSON.stringify(sent[1])).not.toContain('"enabled":true')
    push.stop()
  })
})
