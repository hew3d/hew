/**
 * The state of a plugin's list in Shop Mode (docs/design/plugins/impl/M5-PLAN.md
 * D42, D44 to D48). One list is open at a time. The store has no realm, no
 * React and no wasm: the host gives it the contributions, `callCommand`, a
 * way to turn an entity id into a part, and the events that make it ask
 * again.
 *
 * The list is asked for (`rows`, with the plugin's language) 300 ms after
 * the last trigger: the open, a change of units or language, or the plugin's
 * `hew.ui.sheet.refresh`. A re-ask keeps the rows on screen until the answer
 * comes; only the first ask of an open list is `pending`. Each ask carries a
 * generation, and an answer from an older one, or for a list that has been
 * closed, is dropped.
 */
import { i18n } from '@lingui/core'
import { msg } from '@lingui/core/macro'
import type { NodeRef } from '../panels/nodeModel'
import type { OpenSheet, PluginSheetStore, SheetSection } from '../preview/pluginUiTypes'
import type { ContributionStore, ContributedPlugin } from './contributionStore'
import { localText, NO_LANG, pluginName } from './contributionView'
import type { CallResult } from './hostCore'
import { checkSheetRows, emptyLine, headerLine, type SheetListModel } from './sheetModel'
import { cleanText } from './pluginText'
import type { SheetContribution } from './types'

export type { OpenSheet, PluginSheetStore, SheetRowView, SheetSection } from '../preview/pluginUiTypes'

export interface SheetStoreDeps {
  contributions: ContributionStore
  callCommand(plugin: string, command: string, params: unknown): Promise<CallResult<unknown>>
  /** The part a public entity id names, or null. */
  resolveEntity(publicId: string): NodeRef | null
  /** A value that changes whenever the document does (another document, an
   *  edit, an undo); a row's part is looked up again when it moves. */
  revision(): unknown
  /** Whether a document is open, read at each `menuRows()`. */
  hasDocument(): boolean
  /** The first tag of the plugin's language chain, read at each ask. */
  locale(plugin: string): string
  onUnitsChange(listener: () => void): () => void
  onLanguageChange(listener: () => void): () => void
  /** A line for the plugin's console; `key` (command and reason, no
   *  plugin text) is what the host's one-line-per-10-seconds limit counts. */
  console(plugin: string, text: string, key: string): void
}

export type PluginSheetStoreHandle = PluginSheetStore & {
  /** The debug name, SHEET_STORE_MARK. */
  readonly name: string
  /** What `hew.ui.sheet.refresh` calls, with the manifest's local sheet id. */
  refresh(plugin: string, sheet: string): void
  dispose(): void
}

const DEBOUNCE_MS = 300
const BUSY_RETRY_MS = 500
const CRASHED_TITLE = msg`This plugin stopped working`
const BLOCKED_TITLE = msg`This plugin is blocked and cannot run now`
const MAX_TITLE_CHARS = 64
/** The store's debug name. It is also a loader marker: the text is in Preview code only. */
export const SHEET_STORE_MARK = 'hew-plugin-sheet-store'

type State = OpenSheet['state']
interface Open {
  id: string
  plugin: string
  sheet: string
  title: string
  pluginName: string
}

const stopped = (p: ContributedPlugin): boolean => p.state === 'crashed' || p.state === 'blocked'

export function createPluginSheetStore(deps: SheetStoreDeps): PluginSheetStoreHandle {
  const subs = new Set<() => void>()
  let open: Open | null = null
  let state: State = 'pending'
  let list: SheetListModel | null = null
  // Each entity row's id and entity, and the parts they named at the
  // document revision `resolvedAt` (filled as rows are read).
  let entities = new Map<string, string>()
  let nodes = new Map<string, NodeRef | null>()
  let resolvedAt: unknown = undefined
  let view: OpenSheet | null = null
  let gen = 0
  let debounce: ReturnType<typeof setTimeout> | null = null
  let busy: ReturnType<typeof setTimeout> | null = null
  let disposed = false

  const plugins = (): readonly ContributedPlugin[] => deps.contributions.snapshot().plugins
  const notify = (): void => {
    for (const fn of [...subs]) fn()
  }
  const clearTimers = (): void => {
    if (debounce !== null) clearTimeout(debounce)
    if (busy !== null) clearTimeout(busy)
    debounce = null
    busy = null
  }
  const titleOf = (p: ContributedPlugin, sheet: SheetContribution): string => cleanText(localText(sheet.title, p.lang ?? NO_LANG, sheet.id), MAX_TITLE_CHARS) || sheet.id
  const nameOf = (p: ContributedPlugin): string => pluginName(p.id, p.manifest.name, p.lang ?? NO_LANG)
  const sheetsOf = (p: ContributedPlugin): readonly SheetContribution[] => p.manifest.contributes?.sheets ?? []

  /** The plugin and sheet a menu id names, among the enabled plugins. */
  function find(id: string): { plugin: ContributedPlugin; sheet: SheetContribution } | null {
    if (!id.startsWith('sheet:')) return null
    const rest = id.slice('sheet:'.length)
    const cut = rest.lastIndexOf(':')
    if (cut <= 0) return null
    const pluginId = rest.slice(0, cut)
    const sheetId = rest.slice(cut + 1)
    const plugin = plugins().find((p) => p.id === pluginId)
    const sheet = plugin === undefined ? undefined : sheetsOf(plugin).find((s) => s.id === sheetId)
    return plugin === undefined || sheet === undefined ? null : { plugin, sheet }
  }

  const current = (): { plugin: ContributedPlugin; sheet: SheetContribution } | null => (open === null ? null : find(open.id))

  /** The part a row's entity names in the document as it is now, or null. */
  function nodeOf(rowId: string): NodeRef | null {
    const rev = deps.revision()
    if (!Object.is(rev, resolvedAt)) {
      nodes = new Map()
      resolvedAt = rev
    }
    const known = nodes.get(rowId)
    if (known !== undefined) return known
    const entity = entities.get(rowId)
    if (entity === undefined) return null
    let node: NodeRef | null = null
    try {
      node = deps.resolveEntity(entity)
    } catch {
      node = null
    }
    nodes.set(rowId, node)
    return node
  }

  function schedule(): void {
    if (open === null) return
    const cur = current()
    // A plugin the host reports stopped is asked again when it runs again
    // (the contributions handler). A list stopped by an `unavailable`
    // answer while its plugin runs (replaced or reloaded mid-ask) asks again.
    if (cur === null || stopped(cur.plugin)) return
    if (state === 'stopped') {
      state = 'pending'
      view = null
      notify()
    }
    if (debounce !== null) clearTimeout(debounce)
    if (busy !== null) clearTimeout(busy)
    busy = null
    debounce = setTimeout(() => {
      debounce = null
      void ask()
    }, DEBOUNCE_MS)
  }

  function settle(next: State, nextList: SheetListModel | null): void {
    state = next
    list = nextList
    entities = new Map()
    nodes = new Map()
    resolvedAt = undefined
    if (nextList !== null) {
      for (const s of nextList.sections) {
        for (const r of s.rows) if (r.entity !== null) entities.set(r.id, r.entity)
      }
      for (const id of entities.keys()) nodeOf(id)
    }
    view = null
    notify()
  }

  async function ask(): Promise<void> {
    const cur = current()
    if (open === null || cur === null || stopped(cur.plugin)) return
    const mine = ++gen
    const at = open
    let result: CallResult<unknown>
    try {
      result = await deps.callCommand(at.plugin, cur.sheet.rows, { locale: deps.locale(at.plugin) })
    } catch {
      result = { ok: false, why: 'failed' }
    }
    if (disposed || mine !== gen || open !== at) return
    if (result.ok) {
      const checked = checkSheetRows(result.value)
      if (checked.ok) {
        // oxlint-disable-next-line lingui/no-unlocalized-strings -- console text for the plugin author, English
        for (const cut of checked.cuts) deps.console(at.plugin, `${cur.sheet.rows}: ${cut} was cut to fit`, `${cur.sheet.rows}:cut:${cut.split(' (')[0]}`)
        return settle('ready', checked.list)
      }
      deps.console(at.plugin, `${cur.sheet.rows}: ${checked.why}`, `${cur.sheet.rows}:refused`)
      return settle('unavailable', null)
    }
    if (result.why === 'busy') {
      busy = setTimeout(() => {
        busy = null
        void ask()
      }, BUSY_RETRY_MS)
      return
    }
    settle(result.why === 'unavailable' ? 'stopped' : 'unavailable', null)
  }

  function view_(): OpenSheet {
    const o = open as Open
    const rows = list === null ? 0 : list.sections.reduce((n, s) => n + s.rows.length, 0)
    const sections: SheetSection[] =
      list === null
        ? []
        : list.sections.map((s) => ({
            id: s.id,
            title: s.title,
            // `node` is read live: a row a sheet already drew answers for
            // the document as it is when tapped, not as it was at settle.
            rows: s.rows.map((r) => ({
              id: r.id,
              label: r.label,
              detail: r.detail,
              qty: r.qty,
              get node() {
                return nodeOf(r.id)
              },
            })),
          }))
    let message: string | null = null
    if (state === 'pending') message = i18n._(msg`Getting list…`)
    else if (state === 'unavailable' || state === 'stopped') {
      const name = o.pluginName
      message = i18n._(msg`${name} could not make this list`)
    }
    else if (list !== null && rows === 0) message = emptyLine(list)
    return { id: o.id, title: o.title, pluginName: o.pluginName, peek: state === 'ready' && list !== null ? headerLine(list) : '', state, message, sections }
  }

  function close(): void {
    if (open === null) return
    clearTimers()
    gen++
    open = null
    list = null
    entities = new Map()
    nodes = new Map()
    view = null
    notify()
  }

  const offContributions = deps.contributions.subscribe(() => {
    if (open !== null) {
      const cur = current()
      if (cur === null) {
        close()
        return
      }
      const title = titleOf(cur.plugin, cur.sheet)
      const name = nameOf(cur.plugin)
      if (title !== open.title || name !== open.pluginName) {
        open = { ...open, title, pluginName: name }
        view = null
      }
      if (stopped(cur.plugin) && state !== 'stopped') {
        clearTimers()
        gen++
        state = 'stopped'
        list = null
        entities = new Map()
        nodes = new Map()
        view = null
      } else if (!stopped(cur.plugin) && state === 'stopped') {
        // Its plugin runs (again, or was replaced while an ask said
        // `unavailable`): ask again.
        schedule()
      }
    }
    notify()
  })
  const offUnits = deps.onUnitsChange(() => schedule())
  const offLanguage = deps.onLanguageChange(() => schedule())

  return {
    name: SHEET_STORE_MARK,
    subscribe(fn) {
      subs.add(fn)
      return () => {
        subs.delete(fn)
      }
    },
    menuRows() {
      if (!deps.hasDocument()) return []
      return plugins().flatMap((p) => {
        const name = nameOf(p)
        const title = p.state === 'crashed' ? i18n._(CRASHED_TITLE) : p.state === 'blocked' ? (p.blockedLine ?? i18n._(BLOCKED_TITLE)) : null
        return sheetsOf(p).map((s) => ({ id: `sheet:${p.id}:${s.id}`, text: `${titleOf(p, s)} (${name})`, disabled: title !== null, title }))
      })
    },
    open(id) {
      if (open?.id === id) return
      if (!deps.hasDocument()) return
      const found = find(id)
      if (found === null || stopped(found.plugin)) return
      clearTimers()
      gen++
      open = { id, plugin: found.plugin.id, sheet: found.sheet.id, title: titleOf(found.plugin, found.sheet), pluginName: nameOf(found.plugin) }
      state = 'pending'
      list = null
      entities = new Map()
      nodes = new Map()
      view = null
      schedule()
      notify()
    },
    close,
    current() {
      if (open === null) return null
      // A new object when the document moved, so a sheet drawn from it
      // draws again with the parts as they are now.
      const rev = deps.revision()
      if (!Object.is(rev, resolvedAt) && entities.size > 0) {
        nodes = new Map()
        resolvedAt = rev
        view = null
      }
      return (view ??= view_())
    },
    rowTapped(rowId) {
      const cur = current()
      if (open === null || cur === null || state !== 'ready' || list === null) return
      const command = cur.sheet.onRow
      if (typeof command !== 'string' || command === '') return
      const section = list.sections.find((s) => s.rows.some((r) => r.id === rowId))
      if (section === undefined || nodeOf(rowId) !== null) return
      deps.callCommand(open.plugin, command, { sheet: open.sheet, section: section.id, row: rowId, kind: 'tap' }).then(
        () => {},
        () => {},
      )
    },
    refresh(plugin, sheet) {
      if (open !== null && open.plugin === plugin && open.sheet === sheet) schedule()
    },
    dispose() {
      disposed = true
      clearTimers()
      offContributions()
      offUnits()
      offLanguage()
      subs.clear()
    },
  }
}
