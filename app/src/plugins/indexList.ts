/* oxlint-disable lingui/no-unlocalized-strings -- plugin copy and protocol words; English only until the feature graduates. */
/**
 * What a screen that shows the plugin list shares (Settings > Plugins, and the
 * Shop Mode sheet): reading the cached view, fetching it when it is due
 * (INDEX-PLAN I42), the sentences for each offer (I49, I50), and the versions
 * a press found it could not have (I31).
 */

import { useCallback, useEffect, useRef, useState } from 'react'
import { appVersionString } from '../buildInfo'
import { getCheckSources, useCheckSources } from '../settings/checkSources'
import { errorText, logRefusal } from './pluginError'
import { writeUpdates } from './updateMark'
import type { IndexOffer, IndexView, PluginInstaller } from './types'

/** Opening the page fetches a list older than this. */
export const OPEN_FETCH_AGE_MS = 10 * 60 * 1000

/** What a button for a version Hew could not get says (I31). */
export const GONE_LINE = 'This version is no longer available.'

/** Per installer, so per window: plugin id to the version that could not be
 *  had. A published version's bytes never change, so the two name it. */
const goneVersions = new WeakMap<PluginInstaller, Map<string, string>>()

function goneFor(inst: PluginInstaller): Map<string, string> {
  let marks = goneVersions.get(inst)
  if (marks === undefined) goneVersions.set(inst, (marks = new Map()))
  return marks
}

/** The offer of plugin `id`: the installed copy's, else the listed row's. */
export function offerOf(view: IndexView | null, id: string): IndexOffer | undefined {
  return view?.installed.find((i) => i.id === id)?.offer ?? view?.plugins.find((p) => p.id === id)?.offer
}

/** Whether `offer` is one a button stages. */
export function stageable(offer: IndexOffer | undefined): offer is IndexOffer & { version: string } {
  return offer?.version !== undefined && (offer.kind === 'install' || offer.kind === 'update' || offer.kind === 'replace')
}

/** Whether the row or card of an offer nothing stages says why itself. */
export function offerSpeaks(offer: IndexOffer | undefined): boolean {
  switch (offer?.kind) {
    case 'blocked':
    case 'needsHew':
    case 'needsPlugin':
    case 'unreadable':
    case 'folder':
      return true
    case 'current':
      return offer.newer !== undefined
    default:
      return false
  }
}

export interface PluginList {
  /** The cached view; null until it is first read, and for an installer with
   *  no list at all. */
  view: IndexView | null
  /** A fetch is running. */
  fetching: boolean
  /** Why the last fetch or read failed; a stale view says its own line. */
  error: string | null
  /** The person's Refresh, Check now and Retry. */
  refresh(): Promise<void>
  /** Reads the cached view again; no request. */
  reload(): Promise<IndexView | null>
  /** Whether listed icons that are not cached may be fetched: the setting
   *  is on, or the person has pressed Refresh (I42). */
  fetchIcons: boolean
  /** The one fetch a refused press makes (I31), whatever the check setting
   *  says: whether it reached the list, and the view read after it. */
  fetchNow(): Promise<{ ok: boolean; view: IndexView | null }>
  /** Keeps `version` of `id` as one that could not be had, until a later list
   *  offers something else or the person presses Refresh. */
  markGone(id: string, version: string): void
  isGone(id: string, offer: IndexOffer | undefined): boolean
}

/** The plugin list of `inst`, read again after every store change, fetched
 *  once on mount when it is due, with the update count kept written. */
export function usePluginList(inst: PluginInstaller): PluginList {
  const [view, setView] = useState<IndexView | null>(null)
  const [fetching, setFetching] = useState(false)
  const [error, setError] = useState<string | null>(null)
  // Reads can finish out of order; only the latest one lands.
  const latest = useRef(0)
  const fetchedAt = useRef<number | undefined>(undefined)
  const opened = useRef(false)
  const checks = useCheckSources()
  const [pressed, setPressed] = useState(false)
  const has = typeof inst.indexView === 'function'
  const marks = goneFor(inst)
  // The marks live outside React; this draws them again.
  const [, setMarked] = useState(0)

  const reload = useCallback(async (): Promise<IndexView | null> => {
    if (!has) return null
    const mine = ++latest.current
    try {
      const next = await inst.indexView()
      if (mine !== latest.current) return next
      // A newer list than the one a failure was about: the failure is past.
      if (next.fetchedAt !== undefined && fetchedAt.current !== undefined && next.fetchedAt !== fetchedAt.current) setError(null)
      fetchedAt.current = next.fetchedAt
      if (next.state === 'ready') {
        for (const [id, version] of marks) {
          if (offerOf(next, id)?.version !== version) marks.delete(id)
        }
      }
      setView(next)
      writeUpdates(next)
      return next
    } catch (e) {
      if (mine !== latest.current) return null
      logRefusal(e)
      setError(errorText(e))
      setView((cur) => cur ?? { state: 'none', stale: false, plugins: [], installed: [], updates: 0 })
      return null
    }
  }, [inst, has, marks])

  const fetchNow = useCallback(async (): Promise<{ ok: boolean; view: IndexView | null }> => {
    setError(null)
    setFetching(true)
    let ok = true
    try {
      await inst.indexRefresh()
    } catch (e) {
      ok = false
      logRefusal(e)
      setError(errorText(e))
    }
    const next = await reload()
    setFetching(false)
    return { ok, view: next }
  }, [inst, reload])

  const refresh = useCallback(async (): Promise<void> => {
    setPressed(true)
    marks.clear()
    setMarked((n) => n + 1)
    await fetchNow()
  }, [fetchNow, marks])

  const markGone = useCallback(
    (id: string, version: string): void => {
      marks.set(id, version)
      setMarked((n) => n + 1)
    },
    [marks],
  )
  const isGone = (id: string, offer: IndexOffer | undefined): boolean => stageable(offer) && marks.get(id) === offer.version

  useEffect(() => {
    if (!has) return
    void reload().then((first) => {
      if (first === null || opened.current) return
      opened.current = true
      const old = first.fetchedAt === undefined || Date.now() - first.fetchedAt > OPEN_FETCH_AGE_MS
      if (first.state !== 'off' && getCheckSources() && old) void fetchNow()
    })
    return inst.onChanged(() => void reload())
  }, [inst, has, reload, fetchNow])

  return { view, fetching, error, refresh, reload, fetchIcons: checks || pressed, fetchNow, markGone, isGone }
}

/** The offer for installed plugin `id`; none while the list is off. */
export function installedEntry(view: IndexView | null, id: string): IndexView['installed'][number] | undefined {
  if (view === null || view.state === 'off') return undefined
  return view.installed.find((i) => i.id === id)
}

const namesOf = (offer: IndexOffer): string => offer.needsPlugins.map((p) => p.name || p.id).join(', ')

/** A listed plugin whose installed copy is a developer folder: no button. */
export const FOLDER_LINE = 'Installed from a developer folder'

/** Why a listed plugin's Install is disabled, or null when the offer says
 *  nothing about that. A blocked one has its own line (`blockedLine`). */
export function rowLine(offer: IndexOffer): string | null {
  switch (offer.kind) {
    case 'needsHew':
      return offer.needsHew === undefined ? 'Needs a newer Hew.' : `Needs Hew ${offer.needsHew}. This is Hew ${appVersionString()}.`
    case 'needsPlugin':
      return `Needs ${namesOf(offer)}. Install that first.`
    case 'unreadable':
      return 'Hew cannot read the installed copy. Remove it first.'
    case 'folder':
      return FOLDER_LINE
    default:
      return null
  }
}

/** What an installed plugin's card says of its offer, beside the blocked
 *  line; `fromList` is whether it was installed from the list. */
export function cardLine(offer: IndexOffer, fromList: boolean): string | null {
  switch (offer.kind) {
    case 'needsPlugin':
      return `Version ${offer.version} needs ${namesOf(offer)}.`
    case 'current':
      return offer.newer === undefined ? null : `Version ${offer.newer} needs a newer Hew.`
    case 'unlisted':
      return fromList ? 'No longer on the Hew plugin list.' : null
    default:
      return null
  }
}

/** The card's button for an offer: its label and the version it stages. */
export function cardButton(offer: IndexOffer): { label: string; version: string } | null {
  const { kind, version } = offer
  if (version === undefined || (kind !== 'update' && kind !== 'replace')) return null
  return { label: kind === 'update' ? `Update to ${version}` : `Install ${version}`, version }
}

export const rollbackBlockedLine = (version: string): string => `The Hew plugin list blocked version ${version}.`
