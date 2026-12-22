/**
 * What the Hew plugin list view of the Library's Plugins side shows for one
 * listed plugin: its mark, its by-line and the filter the chip and search
 * leave. The offers are `offerOf`'s and the sentences are `indexList`'s.
 */

import { i18n } from '@lingui/core'
import { msg } from '@lingui/core/macro'
import { cleanText, MAX_NAME_CHARS } from './pluginText'
import type { IndexOffer, IndexPlugin, IndexView } from './types'

export type ListChip = 'all' | 'notInstalled'

/** One listed plugin as its entry and its pane draw it. */
export interface ListedEntry {
  plugin: IndexPlugin
  /** `offerOf`: the installed copy's offer, else the listed row's. */
  offer: IndexOffer | undefined
  /** `IndexView.installed` holds its id. */
  installed: boolean
  /** The version this offer names could not be had (I31). */
  gone: boolean
  /** Nothing may start now: a change is under way, or `gone`. */
  held: boolean
}

/** Whether the list counts plugin `id` as installed. */
export function installedOnList(view: IndexView | null, id: string): boolean {
  return view?.installed.some((i) => i.id === id) ?? false
}

/** The mark an entry shows for an update or a replacement; null otherwise. */
export function listedMark(offer: IndexOffer | undefined): string | null {
  if (offer?.version === undefined) return null
  const { version } = offer
  if (offer.kind === 'update') return i18n._(msg`Update ${version}`)
  if (offer.kind === 'replace') return i18n._(msg`Install ${version}`)
  return null
}

/** "By {author} · {license}", the author and license as the list gives them. */
export function listedBy(plugin: IndexPlugin): string {
  const author = cleanText(plugin.author.name, MAX_NAME_CHARS)
  const license = cleanText(plugin.license, MAX_NAME_CHARS)
  if (author === '') return license
  if (license === '') return i18n._(msg`By ${author}`)
  return i18n._(msg`By ${author} · ${license}`)
}

/** "{version} · By {author} · {license}", as a tile and the pane say it. */
export function listedByLine(plugin: IndexPlugin): string {
  return [plugin.version, listedBy(plugin)].filter((part) => part !== '').join(' · ')
}

/** The listed plugins the chip and the search leave, in the list's order. */
export function filterListed(plugins: IndexPlugin[], installed: (id: string) => boolean, chip: ListChip, query: string): IndexPlugin[] {
  const needle = query.trim().toLocaleLowerCase()
  return plugins.filter(
    (p) =>
      (chip === 'all' || !installed(p.id)) &&
      (needle === '' || [p.name, p.description, p.author.name].some((text) => text.toLocaleLowerCase().includes(needle))),
  )
}
