/**
 * The window's push of its plugins' contributions to the native macOS menu
 * bar, through the `plugin_set_menus` shell command (planned and applied by
 * `preview_only/plugin_menus.rs`).
 *
 * Only macOS desktop has a native menu; Windows, Linux and the web draw the
 * web menu bar and never push. The menu bar is shared by every window, so a
 * window pushes at start, whenever its contributions or toolbar settings
 * change, when it gains focus (even with nothing changed), and when the
 * caller asks (`refresh`, for a change in the window state `when` reads).
 * A window with nothing to show still pushes, so another window's items go.
 * The shell keeps each window's last push and shows the focused one's.
 *
 * The payload holds what the native menu draws and nothing else: no icons,
 * descriptions or titles, and no Shop, dock or context entries. Enabled
 * flags are the ones the window computed (`when`, crashed, blocked). Texts
 * arrive cleaned and capped from the view; the shell adds the
 * `Label (Plugin)` suffix and escapes `&` itself.
 */

import { i18n } from '@lingui/core'
import { msg } from '@lingui/core/macro'
import { errorForLog } from './pluginError'
import * as LogStore from '../log/LogStore'
import type { ContributionsView, MenuNodeView, PluginUi, WhenAppState } from '../preview/pluginUiTypes'
import { compareCodePoints } from './pluginText'

/** The largest push, in bytes of compact JSON: the shell refuses a larger
 *  one (`MAX_PUSH_BYTES`). */
export const MAX_NATIVE_MENU_BYTES = 256 * 1024

/** The first-party menus a plugin may add to. */
export type NativeMenuRoot = 'file' | 'edit' | 'object' | 'view' | 'draw' | 'tools' | 'camera' | 'window' | 'help'

const NATIVE_ROOTS: readonly NativeMenuRoot[] = ['file', 'edit', 'object', 'view', 'draw', 'tools', 'camera', 'window', 'help']

export type NativeMenuNode =
  | { kind: 'item'; id: string; label: string; pluginName: string; enabled: boolean }
  | { kind: 'separator' }
  | { kind: 'submenu'; label: string; items: NativeMenuNode[] }

export interface NativeMenuSpec {
  /** Only the roots with something to add. */
  roots: Partial<Record<NativeMenuRoot, NativeMenuNode[]>>
  pluginMenus: { plugin: string; name: string; items: NativeMenuNode[] }[]
  toolbars: { plugin: string; id: string; pluginName: string; label: string; shown: boolean }[]
  /** The word for View ▸ Toolbars, in the window language. */
  toolbarsTitle: string
  /** Set when plugins were left out to fit: the shell adds "More plugin
   *  commands…" to the Window menu. */
  more?: true
}

/** Drops the separators that open, close or follow another. */
function tidy(nodes: NativeMenuNode[]): NativeMenuNode[] {
  const out: NativeMenuNode[] = []
  for (const n of nodes) {
    if (n.kind === 'separator' && (out.length === 0 || out[out.length - 1].kind === 'separator')) continue
    out.push(n)
  }
  if (out[out.length - 1]?.kind === 'separator') out.pop()
  return out
}

/** `nodes` without the items of the plugins in `left`, as the shell reads
 *  them; a submenu left with nothing goes. */
function nodesOf(nodes: readonly MenuNodeView[], left: ReadonlySet<string>): NativeMenuNode[] {
  const out: NativeMenuNode[] = []
  for (const n of nodes) {
    if (n.kind === 'separator') out.push({ kind: 'separator' })
    else if (n.kind === 'submenu') {
      const items = nodesOf(n.items, left)
      if (items.length > 0) out.push({ kind: 'submenu', label: n.label, items })
    } else if (!left.has(n.plugin)) {
      out.push({ kind: 'item', id: n.id, label: n.label, pluginName: n.pluginName, enabled: n.enabled })
    }
  }
  return tidy(out)
}

function specWithout(view: ContributionsView, left: ReadonlySet<string>): NativeMenuSpec {
  const roots: NativeMenuSpec['roots'] = {}
  for (const r of NATIVE_ROOTS) {
    const nodes = nodesOf(view.roots[r], left)
    if (nodes.length > 0) roots[r] = nodes
  }
  const pluginMenus: NativeMenuSpec['pluginMenus'] = []
  for (const m of view.pluginMenus) {
    if (left.has(m.plugin)) continue
    const items = nodesOf(m.items, left)
    if (items.length > 0) pluginMenus.push({ plugin: m.plugin, name: m.name, items })
  }
  const toolbars = view.toolbars
    .filter((t) => !left.has(t.plugin))
    .map((t) => ({ plugin: t.plugin, id: t.id, pluginName: t.pluginName, label: t.label, shown: t.shown }))
  return { roots, pluginMenus, toolbars, toolbarsTitle: view.words.toolbars, ...(left.size > 0 ? { more: true as const } : {}) }
}

const encoder = new TextEncoder()
const sizeOf = (spec: NativeMenuSpec): number => encoder.encode(JSON.stringify(spec)).length

/** Every plugin a view shows anything of. */
function pluginsIn(view: ContributionsView): string[] {
  const ids = new Set<string>()
  const walk = (nodes: readonly MenuNodeView[]): void => {
    for (const n of nodes) {
      if (n.kind === 'item') ids.add(n.plugin)
      else if (n.kind === 'submenu') walk(n.items)
    }
  }
  for (const r of NATIVE_ROOTS) walk(view.roots[r])
  for (const m of view.pluginMenus) {
    ids.add(m.plugin)
    walk(m.items)
  }
  for (const t of view.toolbars) ids.add(t.plugin)
  return [...ids].sort(compareCodePoints)
}

/** What a window's view puts in the native menu, under
 *  [`MAX_NATIVE_MENU_BYTES`]: when the whole of it is larger, whole plugins
 *  are left out, the last by id first, until it fits. */
export function nativeMenuSpec(view: ContributionsView): NativeMenuSpec {
  const left = new Set<string>()
  let spec = specWithout(view, left)
  if (sizeOf(spec) <= MAX_NATIVE_MENU_BYTES) return spec
  const ids = pluginsIn(view)
  while (ids.length > 0) {
    left.add(ids.pop() as string)
    spec = specWithout(view, left)
    if (sizeOf(spec) <= MAX_NATIVE_MENU_BYTES) return spec
  }
  return spec
}

/** What the push needs from the window. */
export interface NativeMenuPushOptions {
  platform: { isTauri: boolean; isMac: boolean }
  ui: PluginUi
  /** The window state the view is made from, read at each push. */
  input(): { app: WhenAppState; locale?: string; theme: 'light' | 'dark'; busyReason?: string }
  /** Calls `fn` each time this window gains focus; returns how to stop. */
  onFocus(fn: () => void): () => void
  /** The shell's `invoke`. */
  invoke(command: 'plugin_set_menus', args: { spec: NativeMenuSpec }): Promise<unknown>
}

export interface NativeMenuPush {
  /** Pushes again: the window state `when` reads changed. */
  refresh(): void
  /** Clears this window's plugin items and pushes nothing more. */
  stop(): void
}

const EMPTY_TITLE = msg`Toolbars`

/** Starts a window's native menu push (see the module doc). Inert anywhere
 *  but macOS desktop. */
export function startNativeMenuPush(opts: NativeMenuPushOptions): NativeMenuPush {
  if (!(opts.platform.isTauri && opts.platform.isMac)) return { refresh() {}, stop() {} }
  let stopped = false
  let queued = false
  let title = i18n._(EMPTY_TITLE)

  const send = (spec: NativeMenuSpec): void => {
    opts.invoke('plugin_set_menus', { spec }).catch((e: unknown) => {
      // An older or refusing shell: the menu keeps what it had.
      LogStore.log.warn('plugins', `The plugin menus were not taken: ${e instanceof Error ? e.message : errorForLog(e)}`)
    })
  }
  // Pushes made in one task go as one, after it.
  const schedule = (): void => {
    if (stopped || queued) return
    queued = true
    queueMicrotask(() => {
      queued = false
      if (stopped) return
      const spec = nativeMenuSpec(opts.ui.view(opts.input()))
      title = spec.toolbarsTitle
      send(spec)
    })
  }

  const stopUi = opts.ui.subscribe(schedule)
  const stopFocus = opts.onFocus(schedule)
  schedule()

  return {
    refresh: schedule,
    stop() {
      if (stopped) return
      stopped = true
      stopUi()
      stopFocus()
      send({ roots: {}, pluginMenus: [], toolbars: [], toolbarsTitle: title })
    },
  }
}
