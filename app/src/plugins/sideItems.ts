/**
 * One installed plugin (or unreadable record) as the Library's Plugins side
 * draws it: its facts for filtering, and what its row, tile and detail pane
 * say.
 */

import { i18n } from '@lingui/core'
import { msg } from '@lingui/core/macro'
import { cardState } from './cardParts'
import { folderState } from './folderState'
import { needsAttention, type InstalledFacts } from './installedFilter'
import { runView, type HostEntry, type RunView } from './paneData'
import type { PluginLang } from './contributionView'
import { cleanText, displayDescription, displayName, MAX_NAME_CHARS } from './pluginText'
import { isDeveloperFolder, needsConsent, type IndexView, type InstallSource, type Listed } from './types'

export interface SideItem {
  id: string
  listed: Listed
  facts: InstalledFacts
  /** The list's license for it; null when the list does not know it. */
  license: string | null
  card: ReturnType<typeof cardState>
  /** What it is doing; null when it is off, or a folder state says it. */
  run: RunView | null
  folder: ReturnType<typeof folderState>
  /** The folder state is one that belongs in Needs attention. */
  folderWarns: boolean
}

export interface SideItemInput {
  view: IndexView | null
  devMode: boolean | null
  problems: Record<string, string>
  langs: Record<string, PluginLang>
  hosts: Record<string, HostEntry> | null
  /** A plugin's name, for a line that names another. */
  nameOf?: (id: string) => string
}

export function sideItem(listed: Listed, { view, devMode, problems, langs, hosts, nameOf }: SideItemInput): SideItem {
  const id = listed.kind === 'installed' ? listed.installed.id : listed.id
  const card = cardState(view, listed)
  const known = listed.kind !== 'installed' || view === null || view.state === 'off' ? undefined : view.plugins.find((p) => p.id === id)
  const problem = problems[id]
  const host = hosts?.[id]
  const attention = needsAttention(listed, { devMode, problem, view, host })
  if (listed.kind !== 'installed') {
    const facts: InstalledFacts = { id, name: id, description: '', author: null, enabled: null, update: false, attention, developer: false }
    return { id, listed, facts, license: null, card, run: null, folder: null, folderWarns: false }
  }
  const folder = folderState(listed, devMode, problem, nameOf)
  const facts: InstalledFacts = {
    id,
    name: displayName(listed.manifest, langs[id]),
    description: displayDescription(listed.manifest, langs[id]),
    author: known === undefined ? null : cleanText(known.author.name, MAX_NAME_CHARS),
    enabled: listed.installed.enabled,
    update: card.offer?.kind === 'update' || card.offer?.kind === 'replace',
    attention,
    developer: isDeveloperFolder(listed.installed.source),
  }
  const checking = problem === 'folder_not_checked' && devMode !== false && !needsConsent(listed.installed)
  return {
    id,
    listed,
    facts,
    license: known === undefined ? null : cleanText(known.license, MAX_NAME_CHARS),
    card,
    run: folder === null ? runView(listed, host) : null,
    folder,
    folderWarns: folder !== null && !checking,
  }
}

/** "1.0.0 · By Ana · MIT"; the author and license only when the list knows
 *  the plugin. */
export function byLine(item: SideItem): string {
  if (item.listed.kind !== 'installed') return ''
  const { author } = item.facts
  const by = author === null ? null : i18n._(msg`By ${author}`)
  return [item.listed.installed.version, by, item.license].filter((part) => part !== null && part !== '').join(' · ')
}

/** Where a plugin came from, in a few words. */
export function sourceShort(source: InstallSource): string {
  if (source.kind === 'file') return source.origin === 'folder' ? i18n._(msg`Copied from a folder`) : i18n._(msg`From file`)
  if (source.kind === 'dir') return i18n._(msg`Developer folder`)
  if (source.kind === 'index') return i18n._(msg`Hew plugin list`)
  const { kind } = source
  return i18n._(msg`From ${kind}`)
}

/** The mark on a row or tile that has an update; null without one. */
export function updateMarkText(item: SideItem): string | null {
  const { offer, action } = item.card
  if (action === null) return null
  const { version } = action
  return offer?.kind === 'replace' ? i18n._(msg`Install ${version}`) : i18n._(msg`Update ${version}`)
}
