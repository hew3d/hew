/* oxlint-disable lingui/no-unlocalized-strings -- host plumbing for plugin lists; no words a person reads. */
/**
 * What the sheet store (`sheetStore.ts`) sees of the plugin host and the
 * window (docs/design/plugins/impl/M5-PLAN.md D44 to D48): the contributions,
 * `callCommand`, the scene's `node_for_public_id`, and the events that make
 * the store ask again. Made only for a window that asked for it (Shop Mode,
 * through `onPluginSheets`).
 */
import { nodeRefFromJs, type NodeRef } from '../panels/nodeModel'
import type { ContributionStore, ContributedPlugin } from './contributionStore'
import type { CallResult } from './hostCore'
import { createPluginSheetStore, type PluginSheetStoreHandle } from './sheetStore'

export interface SheetFacadeDeps {
  contributions: ContributionStore
  callCommand(plugin: string, command: string, params: unknown): Promise<CallResult<unknown>>
  hostConsole(plugin: string, text: string, key: string): void
  /** The window's scene, or null while none is open. */
  scene(): unknown
  hasDocument(): boolean
  onUnitsChange(listener: () => void): () => void
  onLocaleChange(listener: () => void): () => void
  /** Hew's language, the last tag of every chain. */
  hewLocale(): string
}

/** The kernel's `Scene.node_for_public_id` (preview builds): `{ kind, id }`
 *  with `id` a decimal string, or null. */
interface NodeScene {
  node_for_public_id?: (publicId: string) => { kind?: unknown; id?: unknown } | null
}

const KINDS = new Set(['object', 'group', 'instance'])

/** The part a public id names in the scene, or null. */
export function resolveEntity(scene: unknown, publicId: string): NodeRef | null {
  const found = (scene as NodeScene | null)?.node_for_public_id?.(publicId)
  if (found === null || found === undefined || typeof found.kind !== 'string' || !KINDS.has(found.kind)) return null
  if (typeof found.id !== 'string' || !/^\d{1,20}$/.test(found.id)) return null
  return nodeRefFromJs({ kind: found.kind, id: BigInt(found.id) })
}

const firstTag = (p: ContributedPlugin | undefined, hew: string): string => p?.lang?.chain[0] ?? hew

// A scene is an object; the map is keyed by the object itself.
type SceneKey = Record<string, unknown>

/** The scene and its `document_epoch` (moves on every recorded edit, undo
 *  and redo) as one comparable value; null while there is no scene. */
function revisionOf(scene: unknown, ids: WeakMap<SceneKey, number>, next: { n: number }): string | null {
  if (typeof scene !== 'object' || scene === null) return null
  const key = scene as SceneKey
  let id = ids.get(key)
  if (id === undefined) {
    id = ++next.n
    ids.set(key, id)
  }
  let epoch = ''
  try {
    const read = (scene as { document_epoch?: () => unknown }).document_epoch
    if (typeof read === 'function') epoch = String(read.call(scene))
  } catch {
    epoch = 'gone'
  }
  return `${id}:${epoch}`
}

export function createHostSheetStore(deps: SheetFacadeDeps): PluginSheetStoreHandle {
  const plugins = (): readonly ContributedPlugin[] => deps.contributions.snapshot().plugins
  const sceneIds = new WeakMap<SceneKey, number>()
  const sceneCount = { n: 0 }
  return createPluginSheetStore({
    contributions: deps.contributions,
    callCommand: (plugin, command, params) => deps.callCommand(plugin, command, params),
    resolveEntity: (publicId) => resolveEntity(deps.scene(), publicId),
    revision: () => revisionOf(deps.scene(), sceneIds, sceneCount),
    hasDocument: () => deps.hasDocument(),
    locale: (plugin) => firstTag(plugins().find((p) => p.id === plugin), deps.hewLocale()),
    onUnitsChange: (fn) => deps.onUnitsChange(fn),
    onLanguageChange(fn) {
      // A change in the first tag of any plugin's chain, or in Hew's language.
      let tags = new Map(plugins().map((p) => [p.id, firstTag(p, deps.hewLocale())]))
      const stopContributions = deps.contributions.subscribe(() => {
        const next = new Map(plugins().map((p) => [p.id, firstTag(p, deps.hewLocale())]))
        const moved = [...next].some(([id, tag]) => tags.has(id) && tags.get(id) !== tag)
        tags = next
        if (moved) fn()
      })
      const stopLocale = deps.onLocaleChange(fn)
      return () => {
        stopContributions()
        stopLocale()
      }
    },
    console: (plugin, text, key) => deps.hostConsole(plugin, text, key),
  })
}
