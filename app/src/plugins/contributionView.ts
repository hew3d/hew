/**
 * What a window draws of the plugins' contributions, from the contributions
 * store and the window's own state: pure, with no DOM and no host. The rules
 * for whether an action may run live here too, so that what is drawn and
 * what the host runs cannot differ.
 *
 * Every text a plugin wrote leaves here cleaned and capped. An icon leaves
 * only as a `data:` URL for an `<img>`.
 */

import { i18n } from '@lingui/core'
import type { MessageDescriptor } from '@lingui/core'
import { msg } from '@lingui/core/macro'
import type { ContributionsView, ItemView, MenuNodeView, MenuRootName, PluginMenuView, ToolbarView, WhenAppState } from '../preview/pluginUiTypes'
import type { ContributedPlugin, ContributionsSnapshot } from './contributionStore'
import { cleanText, compareCodePoints, MAX_NAME_CHARS } from './pluginText'
import type { ActionContribution, LocalizableString, MenuEntry, PluginManifest } from './types'
import { deriveSelection, evaluateWhen, parseWhen, type WhenContext } from './when'

export type { ContributionsView, ItemView, MenuNodeView, PluginMenuView, ToolbarView, WhenAppState }

const MAX_DESCRIPTION_CHARS = 200

/** The largest icon drawn, in bytes (the installer's cap, checked again
 *  here because a folder plugin's file may change under it). */
export const MAX_ICON_BYTES = 64 * 1024

const TOOLS_TITLE: MessageDescriptor = msg`Available with plugin tools`
const CRASHED_TITLE: MessageDescriptor = msg`This plugin stopped working`
const BLOCKED_TITLE: MessageDescriptor = msg`This plugin is blocked and cannot run now`

const ROOTS: readonly MenuRootName[] = ['file', 'edit', 'object', 'view', 'draw', 'tools', 'camera', 'window', 'help', 'shop.document', 'shop.settings']

/** The language one plugin's texts are shown in (M5 D35): the tags of its
 *  chain (those with a catalog, the first speaking first), a way to find a
 *  key in them, and Hew's own language for a by-locale map. */
export interface PluginLang {
  chain: string[]
  /** The message under `key` in the first catalog of the chain that has
   *  it, as written; null when none has it. */
  lookup(key: string): string | null
  /** Hew's language, which a by-locale map follows after the chain's first
   *  tag. Absent: the chain's first tag stands for it. */
  hew?: string
}

/** A plugin with no catalogs and no known language. */
export const NO_LANG: PluginLang = { chain: [], lookup: () => null }

/** What a view is made for. */
export interface ViewEnv {
  when: WhenContext
  theme: 'light' | 'dark'
  toolbarShown(key: string): boolean
  /** Plugin windows cannot open here (the Windows desktop, CB-RULINGS
   *  R43): `ui.open:` actions are left out, as in Shop Mode. */
  noWindows?: boolean
  /** Set while a plugin command holds the document: every item is then
   *  disabled and carries this as its `blockedReason`. */
  busyReason?: string
}

const has = (o: object, key: string): boolean => Object.prototype.hasOwnProperty.call(o, key)

/** The text of a manifest string in `lang`. A plain string is itself. A
 *  `{ $t: key }` is the first catalog message in the chain that has the
 *  key, else `fallback` (which the caller names for its site, D34); the
 *  message is used as written. A by-locale map takes the value under the
 *  chain's first tag, else Hew's language, else `en`, else the first key by
 *  code point. */
export function localText(text: LocalizableString | null | undefined, lang: PluginLang, fallback: string): string {
  if (typeof text === 'string') return text
  if (typeof text !== 'object' || text === null || Array.isArray(text)) return ''
  // oxlint-disable-next-line lingui/no-unlocalized-strings -- manifest protocol key
  if (has(text, '$t')) {
    const key = (text as { $t?: unknown }).$t
    if (typeof key !== 'string' || key === '') return fallback
    try {
      return lang.lookup(key) ?? fallback
    } catch {
      return fallback
    }
  }
  const map = text as Record<string, string>
  const first = lang.chain[0]
  const key =
    first !== undefined && has(map, first)
      ? first
      : lang.hew !== undefined && has(map, lang.hew)
        ? lang.hew
        : has(map, 'en')
          ? 'en'
          : Object.keys(map).sort(compareCodePoints)[0]
  const value = key === undefined ? undefined : map[key]
  return typeof value === 'string' ? value : ''
}

/** A plugin's name as shown: cleaned and capped, or its id. */
export function pluginName(id: string, name: LocalizableString | null | undefined, lang: PluginLang): string {
  return cleanText(localText(name, lang, id), MAX_NAME_CHARS) || id
}

/** The badge of a history entry made by a plugin (origin `plugin:<id>`),
 *  or null for any other origin. The name is in the plugin's own language,
 *  enabled or not. */
export function pluginBadge(snapshot: ContributionsSnapshot, connection: string): { text: string; title: string } | null {
  const id = connection.startsWith('plugin:') ? connection.slice('plugin:'.length) : ''
  if (id === '') return null
  const text = pluginName(id, snapshot.names.get(id), snapshot.langs?.get(id) ?? NO_LANG)
  const shownId = cleanText(id, 128)
  return { text, title: i18n._(msg`Changed by the plugin ${text} (${shownId})`) }
}

const ITEM_ID = /^plugin:([^:]+):([^:]+)$/

/** The action an item id names, or null when it names none. */
export function parseItemId(id: string): { plugin: string; action: string } | null {
  const m = ITEM_ID.exec(id)
  return m === null ? null : { plugin: m[1], action: m[2] }
}

/** An icon file's bytes as an SVG `data:` URL, or null when it is too
 *  large. Only ever the source of an `<img>`, which runs nothing in it. */
export function iconDataUrl(bytes: ArrayBuffer): string | null {
  if (bytes.byteLength > MAX_ICON_BYTES) return null
  let binary = ''
  for (const b of new Uint8Array(bytes)) binary += String.fromCharCode(b)
  // oxlint-disable-next-line lingui/no-unlocalized-strings -- data URL, not person text
  return `data:image/svg+xml;base64,${btoa(binary)}`
}

/** A manifest's list, or nothing. */
const list = <T>(value: readonly T[] | undefined): readonly T[] => (Array.isArray(value) ? value : [])

/** The action `id` a manifest declares. */
export function findAction(manifest: PluginManifest, id: string): ActionContribution | undefined {
  return list(manifest.contributes?.actions).find((a) => a.id === id)
}

export const isToolCommand = (command: string): boolean => command.startsWith('tool.activate:') || command.startsWith('tool.toggle:')

export const isWindowCommand = (command: string): boolean => command.startsWith('ui.open:')

/** Whether Shop Mode leaves an action out: it opens a window, or its
 *  command changes the document. */
export function hiddenInShop(manifest: PluginManifest, action: ActionContribution): boolean {
  if (isWindowCommand(action.command)) return true
  const commands = manifest.contributes?.commands
  if (!Array.isArray(commands)) return false
  return (commands as { id?: unknown; class?: unknown }[]).some((c) => c.id === action.command && c.class === 'mutating')
}

/** Whether an action's `when` holds. One that cannot be read does not. */
export function whenHolds(action: ActionContribution, ctx: WhenContext): boolean {
  if (action.when === undefined || action.when === null) return true
  const parsed = parseWhen(action.when)
  return parsed.ok && evaluateWhen(parsed.expr, ctx)
}

type Frame = { kind: string; id: string }

/** The entries of a selection mirror's text; whatever is not one is left
 *  out. */
function mirrorEntries(json: string): Frame[] {
  let parsed: unknown
  try {
    parsed = JSON.parse(json)
  } catch {
    return []
  }
  if (!Array.isArray(parsed)) return []
  return parsed.filter((e): e is Frame => typeof e === 'object' && e !== null && typeof (e as Frame).kind === 'string' && typeof (e as Frame).id === 'string')
}

/** The `when` context of a window's state. Shop has no selection mirror.
 *  The innermost open session's own node does not count as selected, so the
 *  values are those `hew.selection.get` answers. */
export function whenContextFrom(state: WhenAppState): WhenContext {
  const session = state.sessionStack[state.sessionStack.length - 1]
  const entries =
    state.platform === 'shop'
      ? []
      : mirrorEntries(state.selectionMirror).filter((e) => session === undefined || e.kind !== session.kind || e.id !== session.id)
  return {
    selection: deriveSelection(entries.map((e) => e.kind)),
    context: {
      depth: state.sessionStack.length + state.inContext.length,
      kind: (state.inContext[state.inContext.length - 1] ?? session)?.kind ?? 'root',
    },
    tool: { active: state.activeTool },
    document: { saved: state.documentSaved },
    platform: state.platform,
  }
}

/** Drops the separators that open, close or follow another. */
function tidy(nodes: MenuNodeView[]): MenuNodeView[] {
  const out: MenuNodeView[] = []
  for (const n of nodes) {
    if (n.kind === 'separator' && (out.length === 0 || out[out.length - 1].kind === 'separator')) continue
    out.push(n)
  }
  if (out[out.length - 1]?.kind === 'separator') out.pop()
  return out
}

const flatten = (nodes: readonly MenuNodeView[]): ItemView[] =>
  nodes.flatMap((n) => (n.kind === 'item' ? [n] : n.kind === 'submenu' ? flatten(n.items) : []))

/** One plugin's part of the view. */
function pluginPart(p: ContributedPlugin, env: ViewEnv) {
  const shop = env.when.platform === 'shop'
  const lang = p.lang ?? NO_LANG
  const name = pluginName(p.id, p.manifest.name, lang)
  const stopped = p.state === 'crashed' ? i18n._(CRASHED_TITLE) : p.state === 'blocked' ? (p.blockedLine ?? i18n._(BLOCKED_TITLE)) : null
  const text = (value: LocalizableString | null | undefined, max: number, fallback = ''): string => cleanText(localText(value, lang, fallback), max)
  const base = { kind: 'item' as const, plugin: p.id, pluginName: name }

  const actionItem = (action: ActionContribution): ItemView | null => {
    if (shop && hiddenInShop(p.manifest, action)) return null
    if (env.noWindows === true && isWindowCommand(action.command)) return null
    const path = typeof action.icon === 'string' ? action.icon : action.icon?.[env.theme]
    const tool = isToolCommand(action.command)
    return {
      ...base,
      id: `plugin:${p.id}:${action.id}`,
      action: action.id,
      label: text(action.label, MAX_NAME_CHARS, action.id) || action.id,
      description: text(action.description, MAX_DESCRIPTION_CHARS),
      icon: path === undefined ? null : (p.icons.get(path) ?? null),
      enabled: stopped === null && !tool && whenHolds(action, env.when),
      title: stopped ?? (tool ? i18n._(TOOLS_TITLE) : null),
    }
  }

  const item = (ref: string): ItemView | null => {
    if (ref.startsWith('tool:')) {
      const tool = ref.slice('tool:'.length)
      return {
        ...base,
        id: `plugin:${p.id}:${ref}`,
        action: null,
        label: cleanText(tool, MAX_NAME_CHARS),
        description: '',
        icon: null,
        enabled: false,
        title: stopped ?? i18n._(TOOLS_TITLE),
      }
    }
    const action = findAction(p.manifest, ref)
    return action === undefined ? null : actionItem(action)
  }

  /** `i` as drawn while the document is held. */
  const held = (i: ItemView): ItemView => (env.busyReason === undefined ? i : { ...i, enabled: false, blockedReason: env.busyReason })

  const items = (refs: readonly string[]): ItemView[] =>
    refs
      .map(item)
      .filter((i): i is ItemView => i !== null)
      .map(held)

  const menu = (entries: readonly MenuEntry[] | undefined): MenuNodeView[] =>
    tidy(
      list(entries).flatMap((entry): MenuNodeView[] => {
        if (entry === '-') return [{ kind: 'separator' }]
        if (typeof entry === 'string') return items([entry])
        const inner = menu(entry.items)
        return inner.length === 0 ? [] : [{ kind: 'submenu', label: text(entry.submenu, MAX_NAME_CHARS, name) || name, items: inner }]
      }),
    )

  const menus = p.manifest.contributes?.menus ?? {}
  const root = (key: string): MenuNodeView[] => menu(has(menus, key) ? menus[key] : undefined)

  return {
    name,
    root,
    dock(): ItemView[] {
      const seen = new Set<string>()
      return [...flatten(root('dock')), ...flatten(root('context'))].filter((i) => !seen.has(i.id) && seen.add(i.id) !== undefined)
    },
    toolbars: (): ToolbarView[] =>
      list(p.manifest.contributes?.toolbars).map((t) => {
        const key = `${p.id}/${t.id}`
        return {
          key,
          plugin: p.id,
          id: t.id,
          pluginName: name,
          label: text(t.label, MAX_NAME_CHARS, t.id) || t.id,
          shown: env.toolbarShown(key),
          items: items(list(t.items)),
        }
      }),
    palette: (): ItemView[] =>
      list(p.manifest.contributes?.actions)
        .map(actionItem)
        // Left out for its own reasons only: what the held document
        // disables is still listed.
        .filter((i): i is ItemView => i !== null && i.enabled)
        .map(held),
  }
}

/** The view of every plugin's contributions: plugins by id, each in its
 *  manifest's order. */
export function viewContributions(snapshot: ContributionsSnapshot, env: ViewEnv): ContributionsView {
  const shop = env.when.platform === 'shop'
  const roots = Object.fromEntries(ROOTS.map((r) => [r, [] as MenuNodeView[]])) as Record<MenuRootName, MenuNodeView[]>
  const view: ContributionsView = {
    roots,
    pluginMenus: [],
    dockVerbs: [],
    toolbars: [],
    palette: [],
    words: { toolbars: i18n._(msg`Toolbars`), paletteGroup: i18n._(msg`Plugins`) },
  }
  for (const p of snapshot.plugins) {
    const part = pluginPart(p, env)
    for (const r of ROOTS) roots[r].push(...part.root(r))
    // Shop has none of the rest.
    if (shop) continue
    const own = part.root('plugin')
    if (own.length > 0) view.pluginMenus.push({ plugin: p.id, name: part.name, items: own })
    view.dockVerbs.push(...part.dock())
    view.toolbars.push(...part.toolbars())
    view.palette.push(...part.palette())
  }
  return view
}
