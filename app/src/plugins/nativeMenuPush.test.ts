// @vitest-environment jsdom
/* oxlint-disable lingui/no-unlocalized-strings -- test data. */
/**
 * The page's push of plugin contributions to the native macOS menu: what it
 * sends (`plugin_set_menus`, whose planner is
 * `preview_only/plugin_menus.rs`), and when.
 */

import { beforeEach, describe, expect, it, vi } from 'vitest'
import { NATIVE_MENU_LABELS } from '../i18n/nativeMenu'
import { NATIVE_MENU_COMMANDS } from '../i18n/nativeMenuCommands'
import * as LogStore from '../log/LogStore'
import { createContributionStore, type ContributedPlugin, type ContributionStore } from './contributionStore'
import type { WhenAppState } from './contributionView'
import { MAX_NATIVE_MENU_BYTES, nativeMenuSpec, startNativeMenuPush, type NativeMenuSpec } from './nativeMenuPush'
import { createPluginUi } from './pluginUi'
import { setToolbarShown } from './pluginUiState'
import type { PluginContributes } from './types'

const A = 'com.example.alpha'
const B = 'com.example.beta'

const appState = (over: Partial<WhenAppState> = {}): WhenAppState => ({
  platform: 'desktop',
  selectionMirror: '[]',
  sessionStack: [],
  inContext: [],
  activeTool: 'select',
  documentSaved: true,
  ...over,
})

const oneObject = JSON.stringify([{ kind: 'object', id: '1' }])

const contributes: PluginContributes = {
  commands: [{ id: 'mark', class: 'mutating', summary: 'Marks.' }],
  actions: [
    { id: 'mark', label: 'Mark', command: 'mark', when: 'selection.count == 1', description: 'Marks it.', icon: 'icons/mark.svg' },
    { id: 'go', label: { en: 'Go', de: 'Los' }, command: 'mark' },
  ],
  toolbars: [{ id: 'main', label: 'Bar', items: ['mark'] }],
  menus: {
    file: ['go'],
    edit: ['mark', '-', { submenu: 'More', items: ['go', 'tool:pick'] }],
    plugin: ['mark', '-', 'go'],
    context: ['go'],
    dock: ['go'],
    'shop.document': ['go'],
    'shop.settings': ['go'],
  },
}

function plugin(id: string, over: Partial<ContributedPlugin> = {}, c: PluginContributes = contributes, name = id === A ? 'Alpha' : 'Beta'): ContributedPlugin {
  return {
    id,
    manifest: { id, name, version: '1.0.0', contributes: c },
    state: 'enabled',
    blocked: null,
    icons: new Map([['icons/mark.svg', 'data:image/svg+xml;base64,AAAA']]),
    ...over,
  }
}

function publish(store: ContributionStore, ...plugins: ContributedPlugin[]): void {
  store.publish({ plugins, names: new Map(plugins.map((p) => [p.id, p.manifest.name])) })
}

function make(...plugins: ContributedPlugin[]) {
  const store = createContributionStore()
  publish(store, ...plugins)
  const ui = createPluginUi({ store, host: { runAction: vi.fn(async () => 'ran' as const) } })
  return { store, ui }
}

const specOf = (ui: ReturnType<typeof make>['ui'], app = appState()): NativeMenuSpec => nativeMenuSpec(ui.view({ app, theme: 'light' }))

const EMPTY: NativeMenuSpec = { roots: {}, pluginMenus: [], toolbars: [], toolbarsTitle: 'Toolbars' }

const bytes = (spec: NativeMenuSpec): number => new TextEncoder().encode(JSON.stringify(spec)).length

beforeEach(() => localStorage.clear())

describe('the native menu push payload', () => {
  const item = (action: string, label: string, enabled: boolean) => ({ kind: 'item', id: `plugin:${A}:${action}`, label, pluginName: 'Alpha', enabled })

  it('holds the first-party roots, plugin menus and toolbars, and exactly the fields the shell reads', () => {
    const { ui } = make(plugin(A))
    // No icon, tooltip or description; no Shop, dock or context entries.
    expect(specOf(ui)).toEqual({
      roots: {
        file: [item('go', 'Go', true)],
        edit: [
          item('mark', 'Mark', false),
          { kind: 'separator' },
          {
            kind: 'submenu',
            label: 'More',
            items: [item('go', 'Go', true), { kind: 'item', id: `plugin:${A}:tool:pick`, label: 'pick', pluginName: 'Alpha', enabled: false }],
          },
        ],
      },
      pluginMenus: [{ plugin: A, name: 'Alpha', items: [item('mark', 'Mark', false), { kind: 'separator' }, item('go', 'Go', true)] }],
      toolbars: [{ plugin: A, id: 'main', pluginName: 'Alpha', label: 'Bar', shown: true }],
      toolbarsTitle: 'Toolbars',
    })
  })

  it('is empty for a window with no contributions', () => {
    expect(specOf(make().ui)).toEqual(EMPTY)
  })

  it('carries the enabled flags the app computed from its own state', () => {
    const { ui } = make(plugin(A))
    expect(specOf(ui, appState({ selectionMirror: oneObject })).pluginMenus[0].items[0]).toEqual(item('mark', 'Mark', true))
    const crashed = specOf(make(plugin(A, { state: 'crashed' })).ui, appState({ selectionMirror: oneObject }))
    // Shown, disabled.
    expect(crashed.pluginMenus[0].items.filter((n) => n.kind === 'item').map((n) => n.kind === 'item' && n.enabled)).toEqual([false, false])
  })

  it('carries labels in the window language', () => {
    expect(specOf(make(plugin(A, { lang: { chain: ['de'], lookup: () => null } })).ui).roots.file).toEqual([item('go', 'Los', true)])
  })

  it('carries each toolbar check state', () => {
    const { ui } = make(plugin(A))
    setToolbarShown(A, 'main', false)
    expect(specOf(ui).toolbars[0].shown).toBe(false)
  })

  it('carries plugin text cleaned and capped, with no suffix or mnemonic escape of its own', () => {
    const dirty = `Ma\u202Erk &\n\tall\u200B ${'x'.repeat(300)}`
    const clean = `Mark & all ${'x'.repeat(52)}\u2026`
    const c: PluginContributes = {
      commands: contributes.commands,
      actions: [{ id: 'mark', label: dirty, command: 'mark' }],
      toolbars: [{ id: 'main', label: dirty, items: ['mark'] }],
      menus: { edit: [{ submenu: dirty, items: ['mark'] }], plugin: ['mark'] },
    }
    const spec = specOf(make(plugin(A, {}, c, dirty)).ui)
    const node = { kind: 'item', id: `plugin:${A}:mark`, label: clean, pluginName: clean, enabled: true }
    expect(spec.roots.edit).toEqual([{ kind: 'submenu', label: clean, items: [node] }])
    expect(spec.pluginMenus).toEqual([{ plugin: A, name: clean, items: [node] }])
    expect(spec.toolbars).toEqual([{ plugin: A, id: 'main', pluginName: clean, label: clean, shown: true }])
  })

  describe('under the total size cap', () => {
    // Legal manifests that together pass the cap: sixteen entries in each of
    // ten menus, with the longest names allowed.
    const PER_MENU = 16
    const big = (id: string): ContributedPlugin => {
      const label = '\u5bf8'.repeat(64)
      const entries = Array.from({ length: PER_MENU }, (_, i) => `a${i}`)
      const roots = ['file', 'edit', 'object', 'view', 'draw', 'tools', 'camera', 'window', 'help', 'plugin']
      return plugin(
        id,
        {},
        {
          commands: contributes.commands,
          actions: entries.map((a) => ({ id: a, label, command: 'mark' })),
          toolbars: [{ id: 'main', label, items: ['a0'] }],
          menus: Object.fromEntries(roots.map((r) => [r, [{ submenu: label, items: entries }]])),
        },
        label,
      )
    }

    it('is 256 KiB, the shell planner\u2019s number', () => {
      expect(MAX_NATIVE_MENU_BYTES).toBe(256 * 1024)
    })

    it('sends a payload that fits whole', () => {
      const spec = specOf(make(plugin(A), plugin(B)).ui)
      expect(spec.pluginMenus.map((m) => m.plugin)).toEqual([A, B])
      expect(bytes(spec)).toBeLessThanOrEqual(MAX_NATIVE_MENU_BYTES)
      expect(spec).not.toHaveProperty('more')
    })

    // D25: the shell draws `more` as a last item, "More plugin commands…",
    // which opens the command palette.
    it('asks for the "More plugin commands…" item when plugins were left out, within the cap', () => {
      const ids = ['com.example.a', 'com.example.b', 'com.example.c', 'com.example.d', 'com.example.e', 'com.example.f']
      const spec = specOf(make(...ids.map(big)).ui)
      expect(spec.pluginMenus.length).toBeLessThan(ids.length)
      expect(spec).toHaveProperty('more', true)
      expect(bytes(spec)).toBeLessThanOrEqual(MAX_NATIVE_MENU_BYTES)
    })

    it('labels that item and sends it to the command palette', () => {
      expect(NATIVE_MENU_LABELS['win-more-plugin-commands']?.message).toBe('More plugin commands…')
      expect(NATIVE_MENU_COMMANDS['win-more-plugin-commands']).toBe('open-palette')
    })

    it('leaves out whole plugins, last by id first, until the bytes fit', () => {
      const ids = ['com.example.a', 'com.example.b', 'com.example.c', 'com.example.d', 'com.example.e', 'com.example.f']
      const spec = specOf(make(...ids.map(big)).ui)
      expect(bytes(spec)).toBeLessThanOrEqual(MAX_NATIVE_MENU_BYTES)
      const kept = spec.pluginMenus.map((m) => m.plugin)
      expect(kept.length).toBeGreaterThan(0)
      expect(kept.length).toBeLessThan(ids.length)
      expect(kept).toEqual(ids.slice(0, kept.length))
      expect(spec.toolbars.map((t) => t.plugin)).toEqual(kept)
      // What is left out is left out everywhere; what is kept is whole.
      const text = JSON.stringify(spec)
      for (const id of ids.slice(kept.length)) expect(text).not.toContain(id)
      expect(text.split(`"plugin:${kept[0]}:`).length - 1).toBe(10 * 16)
      // No emptied submenu or stray separator is left behind.
      expect(text).not.toContain('"items":[]')
      for (const nodes of Object.values(spec.roots)) {
        expect(nodes[0]?.kind).not.toBe('separator')
        expect(nodes[nodes.length - 1]?.kind).not.toBe('separator')
      }
    })
  })
})

describe('when the native menu is pushed', () => {
  function start(platform = { isTauri: true, isMac: true }, ...plugins: ContributedPlugin[]) {
    const { store, ui } = make(...plugins)
    let selectionMirror = '[]'
    const focus = new Set<() => void>()
    const invoke = vi.fn(async (_command: string, _args: { spec: NativeMenuSpec }): Promise<unknown> => undefined)
    const push = startNativeMenuPush({
      platform,
      ui,
      input: () => ({ app: appState({ selectionMirror }), locale: 'en', theme: 'light' }),
      onFocus: (fn) => {
        focus.add(fn)
        return () => {
          focus.delete(fn)
        }
      },
      invoke,
    })
    return {
      store,
      invoke,
      push,
      focus: () => {
        for (const fn of [...focus]) fn()
      },
      select: (mirror: string) => {
        selectionMirror = mirror
      },
      last: (): NativeMenuSpec => invoke.mock.calls[invoke.mock.calls.length - 1][1].spec,
    }
  }
  const mac = { isTauri: true, isMac: true }
  /** Lets a push that was put off to a later task be made. */
  const settle = (): Promise<void> => new Promise((resolve) => setTimeout(resolve, 0))

  it.each([
    ['Windows or Linux desktop', { isTauri: true, isMac: false }],
    ['a browser on a Mac', { isTauri: false, isMac: true }],
    ['a browser elsewhere', { isTauri: false, isMac: false }],
  ])('never happens on %s', async (_name, platform) => {
    const w = start(platform, plugin(A))
    publish(w.store, plugin(A), plugin(B))
    w.push.refresh()
    w.focus()
    setToolbarShown(A, 'main', false)
    w.push.stop()
    await settle()
    expect(w.invoke).not.toHaveBeenCalled()
  })

  it('happens at start on macOS desktop, through plugin_set_menus', async () => {
    const w = start(mac, plugin(A))
    await settle()
    expect(w.invoke).toHaveBeenCalled()
    expect(w.invoke.mock.calls[0][0]).toBe('plugin_set_menus')
    expect(Object.keys(w.invoke.mock.calls[0][1])).toEqual(['spec'])
    expect(w.last().pluginMenus.map((m) => m.plugin)).toEqual([A])
  })

  it('happens for a window with nothing to show, so another window\u2019s items go', async () => {
    const w = start(mac)
    await settle()
    expect(w.last()).toEqual(EMPTY)
  })

  it('happens on focus even when nothing here has changed, since the menu is shared', async () => {
    const w = start(mac, plugin(A))
    await settle()
    const before = w.invoke.mock.calls.length
    const sent = w.last()
    w.focus()
    await settle()
    expect(w.invoke.mock.calls.length).toBe(before + 1)
    w.focus()
    await settle()
    expect(w.invoke.mock.calls.length).toBe(before + 2)
    expect(w.last()).toEqual(sent)
  })

  it('happens when the plugins change', async () => {
    const w = start(mac, plugin(A))
    await settle()
    publish(w.store, plugin(A), plugin(B))
    await settle()
    expect(w.last().pluginMenus.map((m) => m.plugin)).toEqual([A, B])
    publish(w.store)
    await settle()
    expect(w.last()).toEqual(EMPTY)
  })

  it('happens when a toolbar is shown or hidden', async () => {
    const w = start(mac, plugin(A))
    await settle()
    setToolbarShown(A, 'main', false)
    await settle()
    expect(w.last().toolbars[0].shown).toBe(false)
  })

  it('reads the window state again at each refresh', async () => {
    const w = start(mac, plugin(A))
    await settle()
    expect(w.last().pluginMenus[0].items[0]).toMatchObject({ enabled: false })
    w.select(oneObject)
    w.push.refresh()
    await settle()
    expect(w.last().pluginMenus[0].items[0]).toMatchObject({ enabled: true })
  })

  it('clears the plugin items when it stops, and pushes nothing after', async () => {
    const w = start(mac, plugin(A))
    await settle()
    w.push.stop()
    await settle()
    expect(w.last()).toEqual(EMPTY)
    const calls = w.invoke.mock.calls.length
    publish(w.store, plugin(B))
    setToolbarShown(A, 'main', false)
    w.focus()
    w.push.refresh()
    w.push.stop()
    await settle()
    expect(w.invoke.mock.calls.length).toBe(calls)
  })

  it('survives a shell that refuses a push', async () => {
    const w = start(mac, plugin(A))
    await settle()
    w.invoke.mockRejectedValueOnce(new Error('no such command'))
    w.focus()
    await settle()
    const calls = w.invoke.mock.calls.length
    w.focus()
    await settle()
    expect(w.invoke.mock.calls.length).toBe(calls + 1)
  })

  // D25: a push the shell refused is not swallowed.
  it('logs a push the shell refused', async () => {
    const w = start(mac, plugin(A))
    await settle()
    LogStore.clear()
    w.invoke.mockRejectedValueOnce(new Error('menu_too_large: zzqx'))
    w.focus()
    await settle()
    expect(LogStore.getEntries().map((e) => e.message).join('\n')).toContain('menu_too_large: zzqx')
  })
})
