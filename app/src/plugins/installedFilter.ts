/** Which installed plugins a sidebar row, chip and search show, and how many
 *  each sidebar row counts. */

import { folderState } from './folderState'
import { installedEntry } from './indexList'
import { runView, type HostEntry } from './paneData'
import { blockOf, needsConsent, type IndexView, type Listed } from './types'

export type InstalledView = 'all' | 'updates' | 'attention' | 'developer'
export type Chip = 'all' | 'on' | 'off'

export interface InstalledFacts {
  id: string
  name: string
  description: string
  author: string | null
  /** Null: the record cannot be read. */
  enabled: boolean | null
  update: boolean
  attention: boolean
  developer: boolean
}

const IN_VIEW: Record<InstalledView, (i: InstalledFacts) => boolean> = {
  all: () => true,
  updates: (i) => i.update,
  attention: (i) => i.attention,
  developer: (i) => i.developer,
}

/** The plugins of `view` that `chip` and `query` leave, in the list's order. */
export function filterInstalled(items: InstalledFacts[], view: InstalledView, chip: Chip, query: string): InstalledFacts[] {
  const needle = query.trim().toLocaleLowerCase()
  return items.filter(
    (i) =>
      IN_VIEW[view](i) &&
      (chip === 'all' || i.enabled === (chip === 'on')) &&
      (needle === '' || [i.name, i.description, i.author ?? ''].some((text) => text.toLocaleLowerCase().includes(needle))),
  )
}

export function installedCounts(items: InstalledFacts[]): Record<InstalledView, number> {
  return {
    all: items.length,
    updates: items.filter(IN_VIEW.updates).length,
    attention: items.filter(IN_VIEW.attention).length,
    developer: items.filter(IN_VIEW.developer).length,
  }
}

export function needsAttention(
  listed: Listed,
  { devMode, problem, view, host }: { devMode: boolean | null; problem: string | undefined; view: IndexView | null; host: HostEntry | undefined },
): boolean {
  if (listed.kind !== 'installed') return true
  if (runView(listed, host)?.kind === 'stopped') return true
  if (folderState(listed, devMode, problem) !== null) {
    // A folder Hew is still checking has nothing wrong with it yet.
    const checking = problem === 'folder_not_checked' && devMode !== false && !needsConsent(listed.installed)
    if (!checking) return true
  }
  if (blockOf(listed.installed) !== null) return true
  const offer = installedEntry(view, listed.installed.id)?.offer.kind
  return offer === 'blocked' || offer === 'replace'
}
