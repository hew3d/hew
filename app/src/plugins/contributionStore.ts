/**
 * The contributions store: what this window's plugin host knows about the
 * plugins that may draw menus, toolbars and palette entries. The host
 * writes it; the gated layer that builds the view reads it.
 */

import type { BlockReason, RealmState } from './hostCore'
import type { PluginLang } from './contributionView'
import { compareCodePoints } from './pluginText'
import type { LocalizableString, PluginManifest } from './types'

/** An enabled plugin. */
export interface ContributedPlugin {
  id: string
  manifest: PluginManifest
  state: RealmState
  blocked: BlockReason | null
  /** What the surfaces of a plugin the list blocked say. */
  blockedLine?: string
  /** `data:` URLs by package path, as far as they have been read. */
  icons: ReadonlyMap<string, string>
  /** The language its texts are shown in (D35). Absent: no catalogs. */
  lang?: PluginLang
}

export interface ContributionsSnapshot {
  /** Ordered by id, by code point. */
  plugins: readonly ContributedPlugin[]
  /** The name of every installed plugin, disabled ones included. */
  names: ReadonlyMap<string, LocalizableString>
  /** The language of every installed plugin, disabled ones included, which
   *  names it in a history badge. Absent: none has catalogs. */
  langs?: ReadonlyMap<string, PluginLang>
}

export interface ContributionStore {
  /** The same object until the next `publish`. */
  snapshot(): ContributionsSnapshot
  subscribe(fn: () => void): () => void
  publish(next: ContributionsSnapshot): void
}

export function createContributionStore(): ContributionStore {
  let current: ContributionsSnapshot = { plugins: [], names: new Map() }
  const subscribers = new Set<() => void>()
  return {
    snapshot: () => current,
    subscribe(fn) {
      subscribers.add(fn)
      return () => {
        subscribers.delete(fn)
      }
    },
    publish(next) {
      current = { plugins: [...next.plugins].sort((a, b) => compareCodePoints(a.id, b.id)), names: next.names, langs: next.langs }
      for (const fn of [...subscribers]) fn()
    },
  }
}
